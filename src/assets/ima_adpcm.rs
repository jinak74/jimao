#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

pub(crate) const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

pub(crate) const INDEX_ADJUST: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

pub(crate) const MAX_STEP_INDEX: i32 = 0x58;

const fn nibble_delta(step: i32, nibble: usize) -> i32 {
    let code = (nibble as u8) & 0x07;
    let mut diff = step >> 3;
    if code & 0x04 != 0 {
        diff += step;
    }
    if code & 0x02 != 0 {
        diff += step >> 1;
    }
    if code & 0x01 != 0 {
        diff += step >> 2;
    }
    if nibble & 0x08 != 0 { -diff } else { diff }
}

const NIBBLE_DELTA: [[i32; 16]; 89] = {
    let mut table = [[0i32; 16]; 89];
    let mut index = 0;
    while index < STEP_TABLE.len() {
        let mut nibble = 0;
        while nibble < 16 {
            table[index][nibble] = nibble_delta(STEP_TABLE[index], nibble);
            nibble += 1;
        }
        index += 1;
    }
    table
};

#[derive(Clone, Copy)]
pub(crate) struct ImaAdpcmState {
    index: i32,
    predicted: i32,
}

impl ImaAdpcmState {
    pub(crate) fn new() -> Self {
        Self {
            index: 0,
            predicted: 0,
        }
    }

    pub(crate) fn set_state(&mut self, predicted: i32, index: i32) {
        self.predicted = predicted;
        self.index = index.clamp(0, MAX_STEP_INDEX);
    }

    pub(crate) fn decode_nibble(&mut self, nibble: u8) -> i16 {
        let nibble = usize::from(nibble & 0x0F);
        self.predicted += NIBBLE_DELTA[self.index as usize][nibble];
        self.predicted = self.predicted.clamp(-32768, 32767);
        self.index += INDEX_ADJUST[nibble & 7];
        self.index = self.index.clamp(0, MAX_STEP_INDEX);
        self.predicted as i16
    }
}

pub(crate) fn decode_nibbles(data: &[u8], state: &mut ImaAdpcmState, out: &mut Vec<i16>) {
    if let Some(samples) = data.len().checked_mul(2) {
        out.reserve(samples);
    }
    for &byte in data {
        out.push(state.decode_nibble(byte & 0x0F));
        out.push(state.decode_nibble((byte >> 4) & 0x0F));
    }
}

const PREAMBLE_BYTES_PER_CHANNEL: usize = 4;

const GROUP_BYTES_PER_CHANNEL: usize = 4;

pub fn decode_blocks(data: &[u8], channels: u16, block_align: u32) -> Vec<i16> {
    let mut out: Vec<i16> = Vec::with_capacity(data.len() * 2 + usize::from(channels.max(1)));
    let mut decoder = ImaBlockDecoder::new(channels, block_align);
    while decoder.decode_next(data, &mut out) {}
    out
}

pub(crate) struct ImaBlockDecoder {
    channels: usize,
    block_align: usize,

    pos: usize,
    states: Vec<ImaAdpcmState>,

    ended: bool,
}

impl ImaBlockDecoder {
    pub(crate) fn new(channels: u16, block_align: u32) -> Self {

        let channels = channels.max(1) as usize;
        let block_align = block_align as usize;
        Self {
            channels,
            block_align,
            pos: 0,
            states: (0..channels).map(|_| ImaAdpcmState::new()).collect(),

            ended: block_align < PREAMBLE_BYTES_PER_CHANNEL * channels,
        }
    }

    pub(crate) fn decode_next(&mut self, data: &[u8], out: &mut Vec<i16>) -> bool {
        let (channels, block_align, pos) = (self.channels, self.block_align, self.pos);
        if self.ended || pos >= data.len() {
            return false;
        }
        let preamble = PREAMBLE_BYTES_PER_CHANNEL * channels;
        let group = GROUP_BYTES_PER_CHANNEL * channels;

        let real = &data[pos..(pos + block_align).min(data.len())];
        let stale_padded;
        let block: &[u8] = if real.len() == block_align {
            real
        } else if pos >= block_align {

            let mut buffer = Vec::with_capacity(block_align);
            buffer.extend_from_slice(real);
            buffer.extend_from_slice(&data[pos - block_align + real.len()..pos]);
            stale_padded = buffer;
            &stale_padded
        } else {

            if real.len() < preamble {
                self.ended = true;
                return false;
            }
            &real[..preamble + (real.len() - preamble) / group * group]
        };

        let block_out_start = out.len();

        let mut rejected = !(block.len() - preamble).is_multiple_of(group);
        for (ch, state) in self.states.iter_mut().enumerate() {
            if rejected {
                break;
            }
            let base = ch * PREAMBLE_BYTES_PER_CHANNEL;
            let predictor = i16::from_le_bytes([block[base], block[base + 1]]) as i32;
            let step_index = block[base + 2] as i32;
            let reserved = block[base + 3];
            if step_index > MAX_STEP_INDEX || reserved != 0 {
                rejected = true;
                break;
            }
            state.set_state(predictor, step_index);
            out.push(predictor as i16);
        }
        if rejected {
            out.truncate(block_out_start);
            self.ended = true;
            return false;
        }

        let payload = &block[preamble..];
        if group != 0
            && let Some(groups) = payload.len().checked_div(group)
            && let Some(frames) = groups.checked_mul(8)
            && let Some(samples) = frames.checked_mul(channels)
        {
            out.reserve(samples);
        }
        if channels == 1 {
            let mut state = self.states[0];
            decode_nibbles(payload, &mut state, out);
            self.states[0] = state;
        } else {
            let mut group_start = out.len();
            for chunk in payload.chunks_exact(group) {
                out.resize(group_start + 8 * channels, 0);
                let frames = &mut out[group_start..];
                for (ch, slot) in self.states.iter_mut().enumerate() {
                    let mut state = *slot;
                    let bytes = &chunk[ch * GROUP_BYTES_PER_CHANNEL..][..GROUP_BYTES_PER_CHANNEL];
                    let mut frame = 0usize;
                    for &byte in bytes {
                        frames[frame * channels + ch] = state.decode_nibble(byte & 0x0F);
                        frame += 1;
                        frames[frame * channels + ch] = state.decode_nibble((byte >> 4) & 0x0F);
                        frame += 1;
                    }
                    *slot = state;
                }
                group_start += 8 * channels;
            }
        }

        self.pos += block_align;
        true
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    const IMAGE_STEP_TABLE_BYTES: &[u8] = &[
        0x07, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00,
        0x00, 0x0b, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x0e, 0x00,
        0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00, 0x13, 0x00, 0x00, 0x00, 0x15,
        0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x19, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x00,
        0x1f, 0x00, 0x00, 0x00, 0x22, 0x00, 0x00, 0x00, 0x25, 0x00, 0x00, 0x00, 0x29, 0x00, 0x00,
        0x00, 0x2d, 0x00, 0x00, 0x00, 0x32, 0x00, 0x00, 0x00, 0x37, 0x00, 0x00, 0x00, 0x3c, 0x00,
        0x00, 0x00, 0x42, 0x00, 0x00, 0x00, 0x49, 0x00, 0x00, 0x00, 0x50, 0x00, 0x00, 0x00, 0x58,
        0x00, 0x00, 0x00, 0x61, 0x00, 0x00, 0x00, 0x6b, 0x00, 0x00, 0x00, 0x76, 0x00, 0x00, 0x00,
        0x82, 0x00, 0x00, 0x00, 0x8f, 0x00, 0x00, 0x00, 0x9d, 0x00, 0x00, 0x00, 0xad, 0x00, 0x00,
        0x00, 0xbe, 0x00, 0x00, 0x00, 0xd1, 0x00, 0x00, 0x00, 0xe6, 0x00, 0x00, 0x00, 0xfd, 0x00,
        0x00, 0x00, 0x17, 0x01, 0x00, 0x00, 0x33, 0x01, 0x00, 0x00, 0x51, 0x01, 0x00, 0x00, 0x73,
        0x01, 0x00, 0x00, 0x98, 0x01, 0x00, 0x00, 0xc1, 0x01, 0x00, 0x00, 0xee, 0x01, 0x00, 0x00,
        0x20, 0x02, 0x00, 0x00, 0x56, 0x02, 0x00, 0x00, 0x92, 0x02, 0x00, 0x00, 0xd4, 0x02, 0x00,
        0x00, 0x1c, 0x03, 0x00, 0x00, 0x6c, 0x03, 0x00, 0x00, 0xc3, 0x03, 0x00, 0x00, 0x24, 0x04,
        0x00, 0x00, 0x8e, 0x04, 0x00, 0x00, 0x02, 0x05, 0x00, 0x00, 0x83, 0x05, 0x00, 0x00, 0x10,
        0x06, 0x00, 0x00, 0xab, 0x06, 0x00, 0x00, 0x56, 0x07, 0x00, 0x00, 0x12, 0x08, 0x00, 0x00,
        0xe0, 0x08, 0x00, 0x00, 0xc3, 0x09, 0x00, 0x00, 0xbd, 0x0a, 0x00, 0x00, 0xd0, 0x0b, 0x00,
        0x00, 0xff, 0x0c, 0x00, 0x00, 0x4c, 0x0e, 0x00, 0x00, 0xba, 0x0f, 0x00, 0x00, 0x4c, 0x11,
        0x00, 0x00, 0x07, 0x13, 0x00, 0x00, 0xee, 0x14, 0x00, 0x00, 0x06, 0x17, 0x00, 0x00, 0x54,
        0x19, 0x00, 0x00, 0xdc, 0x1b, 0x00, 0x00, 0xa5, 0x1e, 0x00, 0x00, 0xb6, 0x21, 0x00, 0x00,
        0x15, 0x25, 0x00, 0x00, 0xca, 0x28, 0x00, 0x00, 0xdf, 0x2c, 0x00, 0x00, 0x5b, 0x31, 0x00,
        0x00, 0x4b, 0x36, 0x00, 0x00, 0xb9, 0x3b, 0x00, 0x00, 0xb2, 0x41, 0x00, 0x00, 0x44, 0x48,
        0x00, 0x00, 0x7e, 0x4f, 0x00, 0x00, 0x71, 0x57, 0x00, 0x00, 0x2f, 0x60, 0x00, 0x00, 0xce,
        0x69, 0x00, 0x00, 0x62, 0x74, 0x00, 0x00, 0xff, 0x7f, 0x00, 0x00,
    ];

    const IMAGE_INDEX_TABLE_BYTES: &[u8] = &[
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x02, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x08, 0x00,
        0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
        0x08, 0x00, 0x00, 0x00,
    ];

    fn as_i32_le(bytes: &[u8]) -> Vec<i32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    #[test]
    fn ima_step_table_matches_image_bytes() {
        let image = as_i32_le(IMAGE_STEP_TABLE_BYTES);
        assert_eq!(image.len(), STEP_TABLE.len(), "step table length");
        assert_eq!(image.as_slice(), STEP_TABLE.as_slice());
    }

    #[test]
    fn ima_index_table_matches_image_bytes() {
        let image = as_i32_le(IMAGE_INDEX_TABLE_BYTES);
        assert_eq!(image.len(), 16, "native table is 16 x i32");

        assert_eq!(&image[0..8], &image[8..16], "native halves must mirror");
        for (i, &want) in image[0..8].iter().enumerate() {
            assert_eq!(INDEX_ADJUST[i], want, "index adjust entry {i}");
        }
    }

    #[test]
    fn adpcm_nibble_matches_original_engine_emulation_vectors() {
        const VECTORS: &[(i32, i32, u8, i16)] = &[
            (0, 0, 0x0, 0),
            (0, 0, 0x3, 4),
            (0, 0, 0x5, 8),
            (0, 0, 0x7, 11),
            (0, 0, 0x8, 0),
            (0, 0, 0xB, -4),
            (0, 0, 0xF, -11),
            (0, 4, 0x7, 19),
            (0, 4, 0xF, -19),
            (24, 40, 0x7, 655),
            (24, 40, 0xA, -186),
            (36, 64, 0x5, 4609),
            (36, 64, 0xD, -4537),
            (60, 84, 0x7, 32767),
            (60, 84, 0xF, -32768),
        ];
        for &(pred, idx, nibble, expected) in VECTORS {
            let mut state = ImaAdpcmState::new();
            state.set_state(pred, idx);
            assert_eq!(
                state.decode_nibble(nibble),
                expected,
                "state ({pred},{idx}) nibble {nibble:#x}"
            );
        }
    }

    const ABIRJ01A_TAIL_BLOCK: &[u8] = &[
        0xf8, 0xff, 0x01, 0x00, 0x17, 0xbc, 0x33, 0xa1, 0x1b, 0x00, 0x90, 0x3a, 0xb5, 0x2c, 0x92,
        0x10, 0xb2, 0x9c, 0x32, 0xb3, 0x2d, 0x21, 0xcb, 0x79, 0xa1, 0x0a, 0x31, 0xc0, 0x1a, 0x23,
        0xbb, 0x4b, 0xb2, 0x1b, 0x13, 0x11, 0xd9, 0x39, 0x92, 0xa9, 0x30, 0x90, 0x0a, 0x11, 0x11,
        0x1a, 0x91, 0x09, 0x11, 0x09, 0x00, 0x00,
    ];

    const ABIRJ01A_TAIL_SAMPLES: &[i16] = &[
        -8, 7, 13, -5, -20, -6, 8, 12, 5, -5, -2, -1, 0, 1, 0, -3, 1, 9, 1, -10, -3, 3, 0, 1, 4, 7,
        3, -4, -7, -2, 2, 6, 2, -6, 0, 3, 8, 1, -6, -9, 6, 12, 2, -6, -5, -1, 7, 8, -2, -8, -5, 2,
        7, 3, -1, -5, 2, 7, 0, -4, -3, 1, 2, 3, 4, 3, -5, -8, 0, 5, 2, 1, -2, -2, 2, 2, 1, -2, -2,
        -1, 0, 1, 2, -1, 0, 1, 0, -1, -1, 0, 1, 0, 0, 0, 0, 0, 0,
    ];

    const GTIMESHI_STEREO_BYTES: &[u8] = &[
        0x3d, 0xda, 0x45, 0x00, 0x40, 0x18, 0x4a, 0x00, 0x07, 0x90, 0x09, 0x4a, 0x8d, 0x10, 0xa1,
        0xc6, 0x1c, 0x90, 0xa0, 0x5a, 0xa2, 0x90, 0x00, 0x98, 0x8f, 0xa8, 0x42, 0x90, 0xb8, 0xd3,
        0x97, 0x82, 0x19, 0x1a, 0x01, 0x0d, 0xa8, 0x48, 0x29, 0x8d, 0x81, 0x2b, 0xb4, 0x99,
    ];

    const GTIMESHI_STEREO_SAMPLES: &[i16] = &[
        -9667, 6208, 378, -5657, 1813, -7236, 3118, -5801, -441, -1886, -3676, 1673, -2696, -3720,
        -7153, 9027, 141, -6609, -8684, 3902, -5125, -5653, -4047, -3916, -6988, -8653, -6097,
        -7218, -10149, -5913, -13832, -7099, -6466, -10334, -21174, -11314, -23276, -17554, -25187,
        -11881, -32768, -19984, -24872, -3804, -11950, -10741, -10213, -230, -14950, -2141, -19256,
        -3878, -15341, -11774, -21273, -13209, -18038, -1462, -15097, -6199, -14206, 979, -23121,
        -13378, -21935, -15289,
    ];

    #[test]
    fn retail_mono_tail_block_matches_native_block_decode() {

        let out = decode_blocks(ABIRJ01A_TAIL_BLOCK, 1, 512);

        assert_eq!(out.len(), 97);

        assert_eq!(
            out[0],
            i16::from_le_bytes([ABIRJ01A_TAIL_BLOCK[0], ABIRJ01A_TAIL_BLOCK[1]])
        );
        assert_eq!(out.as_slice(), ABIRJ01A_TAIL_SAMPLES);
    }

    #[test]
    fn retail_stereo_block_matches_native_interleave() {
        let aligned = &GTIMESHI_STEREO_BYTES[..40];
        let out = decode_blocks(aligned, 2, 1024);

        assert_eq!(out.len(), 66);
        assert_eq!(out[0], i16::from_le_bytes([aligned[0], aligned[1]]));
        assert_eq!(out[1], i16::from_le_bytes([aligned[4], aligned[5]]));

        assert!(out.as_chunks::<2>().0.iter().all(|f| f[0] != f[1]));
        assert_eq!(out.as_slice(), GTIMESHI_STEREO_SAMPLES);

        assert!(out.contains(&-32768));
    }

    #[test]
    fn ragged_stride_drops_the_block_like_the_native() {

        let ragged = vec![0u8; 26];
        assert!(decode_blocks(&ragged, 1, 13).is_empty());

        assert_eq!((512 - 4) % 4, 0);
        assert_eq!((1024 - 8) % 8, 0);
    }

    #[test]
    fn end_of_stream_flush_pads_from_the_previous_block_like_the_native() {

        let block0: Vec<u8> = vec![
            0x64, 0x00, 0x05, 0x00, 0x3c, 0x91, 0x27, 0x08, 0xa5, 0x1f, 0x60, 0xd3,
        ];
        let tail: Vec<u8> = vec![0x10, 0x00, 0x02, 0x00, 0x8f, 0x41];

        let mut data = block0.clone();
        data.extend_from_slice(&tail);
        let out = decode_blocks(&data, 1, 12);

        assert_eq!(out.len(), 34, "the short tail still decodes a full stride");

        let mut expected_buffer = tail.clone();
        expected_buffer.extend_from_slice(&block0[6..]);
        assert_eq!(expected_buffer.len(), 12);
        assert_eq!(
            &out[17..],
            decode_blocks(&expected_buffer, 1, 12).as_slice()
        );
    }

    #[test]
    fn retail_sound_shapes_decode_the_native_block_count() {

        let mut mono = vec![0x11u8; 14_388];
        for start in (0..mono.len()).step_by(512) {
            mono[start..start + 4].fill(0);
        }
        assert_eq!(decode_blocks(&mono, 1, 512).len(), 29 * 1017);

        let mut stereo = vec![0x11u8; 41_212];
        for start in (0..stereo.len()).step_by(1024) {
            stereo[start..start + 8].fill(0);
        }
        assert_eq!(decode_blocks(&stereo, 2, 1024).len(), 41 * 1017 * 2);
    }

    #[test]
    fn lone_short_block_decodes_whole_groups_only() {

        let out = decode_blocks(GTIMESHI_STEREO_BYTES, 2, 1024);
        assert_eq!(out.len(), 66);
        assert_eq!(out.as_slice(), GTIMESHI_STEREO_SAMPLES);
    }

    #[test]
    fn invalid_preamble_stops_the_stream_like_the_native() {

        let mut data = vec![0x00, 0x00, 0x00, 0x00];
        data.extend_from_slice(&[0x11; 8]);
        data.extend_from_slice(&[0x00, 0x00, 0x59, 0x00]);
        data.extend_from_slice(&[0x11; 8]);
        let out = decode_blocks(&data, 1, 12);
        assert_eq!(out.len(), 17, "first block only: 1 + 8 bytes x 2 nibbles");

        let mut data = vec![0x00, 0x00, 0x00, 0x00];
        data.extend_from_slice(&[0x11; 8]);
        data.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
        data.extend_from_slice(&[0x11; 8]);
        assert_eq!(decode_blocks(&data, 1, 12).len(), 17);
    }

    #[test]
    fn zero_block_align_decodes_nothing() {

        assert!(decode_blocks(ABIRJ01A_TAIL_BLOCK, 1, 0).is_empty());
        assert!(decode_blocks(ABIRJ01A_TAIL_BLOCK, 1, 3).is_empty());
    }

    #[test]
    fn multi_block_state_restarts_from_each_preamble() {

        let mut block = vec![0x64, 0x00, 0x05, 0x00];
        block.extend_from_slice(&[0x3c, 0x91, 0x27, 0x08, 0xa5, 0x1f, 0x60, 0xd3]);
        let mut data = block.clone();
        data.extend_from_slice(&block);
        let out = decode_blocks(&data, 1, 12);
        assert_eq!(out.len(), 34);
        assert_eq!(&out[..17], &out[17..]);
        assert_eq!(out[0], 100);
    }

    #[test]
    fn step_index_walks_and_clamps_at_both_ends() {

        let mut state = ImaAdpcmState::new();
        state.decode_nibble(0x0);
        assert_eq!(state.index, 0);
        state.decode_nibble(0x7);
        assert_eq!(state.index, 8);
        state.decode_nibble(0xF);
        assert_eq!(state.index, 16);
        state.set_state(0, MAX_STEP_INDEX);
        state.decode_nibble(0x7);
        assert_eq!(state.index, MAX_STEP_INDEX, "upper clamp");
        assert_eq!(STEP_TABLE[MAX_STEP_INDEX as usize], 32767);
    }

    #[test]
    fn nibble_run_decodes_low_nibble_first() {
        let mut state = ImaAdpcmState::new();
        let mut out: Vec<i16> = Vec::new();

        decode_nibbles(&[0x70], &mut state, &mut out);
        assert_eq!(out, vec![0, 11]);
    }
}
