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

pub struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
    bits_total: usize,
}

impl<'a> BitReader<'a> {

    #[inline]
    pub fn new(data: &'a [u8], bits_total: usize) -> Self {
        debug_assert!(bits_total <= data.len() * 8);
        Self {
            data,
            bit_pos: 0,
            bits_total,
        }
    }

    #[inline]
    pub fn from_bytes(data: &'a [u8]) -> Self {
        Self::new(data, data.len() * 8)
    }

    #[inline]
    pub fn pos(&self) -> usize {
        self.bit_pos
    }

    #[inline]
    pub fn bits_left(&self) -> isize {
        self.bits_total as isize - self.bit_pos as isize
    }

    #[inline]
    pub fn skip(&mut self, n: usize) {
        self.bit_pos += n;
    }

    #[inline]
    pub fn read_bit(&mut self) -> Result<bool, AssetError> {
        if self.bits_left() < 1 {
            return Err(AssetError::BinkError {
                reason: "bitstream exhausted".to_string(),
            });
        }
        let byte = self.data[self.bit_pos >> 3];
        let bit = (byte >> (self.bit_pos & 7)) & 1;
        self.bit_pos += 1;
        Ok(bit != 0)
    }

    #[inline]
    pub fn read_bits(&mut self, n: u32) -> Result<u32, AssetError> {
        debug_assert!(n <= 32, "read_bits called with n > 32");
        if (self.bits_left() as i64) < n as i64 {
            return Err(AssetError::BinkError {
                reason: format!("bitstream exhausted reading {} bits", n),
            });
        }

        let value = gather_bits(self.data, self.bit_pos, n);
        self.bit_pos += n as usize;
        Ok(value)
    }

    #[inline]
    pub fn align_to_dword(&mut self) {
        let rem = self.bit_pos & 31;
        if rem != 0 {
            self.bit_pos += 32 - rem;
        }
    }
}

const VLC_MAX_BITS: u32 = 13;

pub struct VlcTable {

    entries: Vec<u32>,

    bits: u32,
}

impl VlcTable {

    pub fn build(codes: &[u8; 16], lengths: &[u8; 16]) -> Result<Self, AssetError> {
        let max_len = *lengths.iter().max().unwrap_or(&0) as u32;
        if max_len == 0 || max_len > VLC_MAX_BITS {
            return Err(AssetError::BinkError {
                reason: format!("VLC max length {} out of range", max_len),
            });
        }

        let bits = max_len;
        let size = 1usize << bits;
        let mut entries = vec![u32::MAX; size];

        for sym in 0..16u32 {
            let len = lengths[sym as usize] as u32;
            if len == 0 {
                continue;
            }
            let code = codes[sym as usize] as u32;

            let high_bits = bits - len;
            let entry = (len << 16) | sym;
            for high in 0..(1u32 << high_bits) {
                let idx = (code | (high << len)) as usize;
                entries[idx] = entry;
            }
        }

        if entries.contains(&u32::MAX) {
            return Err(AssetError::BinkError {
                reason: "VLC table has gaps — codes do not tile the code space".to_string(),
            });
        }

        Ok(Self { entries, bits })
    }

    #[inline]
    pub fn decode_vlc(&self, reader: &mut BitReader<'_>) -> Result<u32, AssetError> {

        let peek = peek_bits(reader, self.bits);
        let entry = self.entries[peek as usize];
        let len = entry >> 16;
        let sym = entry & 0xFFFF;
        reader.skip(len as usize);
        Ok(sym)
    }
}

#[inline]
fn gather_bits(data: &[u8], mut bit_pos: usize, mut remaining: u32) -> u32 {
    if remaining > 0 && remaining <= 32 {
        let byte_idx = bit_pos >> 3;
        let bit_in_byte = (bit_pos & 7) as u32;
        let nbytes = ((bit_in_byte + remaining).div_ceil(8)) as usize;
        if nbytes <= 8 && byte_idx.checked_add(nbytes).is_some_and(|end| end <= data.len()) {
            let mut buf = [0u8; 8];
            buf[..nbytes].copy_from_slice(&data[byte_idx..byte_idx + nbytes]);
            let word = u64::from_le_bytes(buf);
            let mask = if remaining == 32 {
                u64::from(u32::MAX)
            } else {
                (1u64 << remaining) - 1
            };
            return ((word >> bit_in_byte) & mask) as u32;
        }
    }
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    while remaining > 0 {
        let byte_idx = bit_pos >> 3;
        let bit_in_byte = (bit_pos & 7) as u32;
        let take = (8 - bit_in_byte).min(remaining);
        let byte = data[byte_idx] as u64;
        let chunk = (byte >> bit_in_byte) & ((1u64 << take) - 1);
        result |= chunk << shift;
        shift += take;
        bit_pos += take as usize;
        remaining -= take;
    }
    result as u32
}

fn peek_bits(r: &BitReader<'_>, n: u32) -> u32 {
    let have = r.bits_left();
    if have <= 0 {
        return 0;
    }
    let take = if have >= n as isize { n } else { have as u32 };
    gather_bits(r.data, r.bit_pos, take)
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn read_single_bits_lsb_first() {

        let data = [0xA3u8];
        let mut r = BitReader::from_bytes(&data);
        assert!(r.read_bit().unwrap());
        assert!(r.read_bit().unwrap());
        assert!(!r.read_bit().unwrap());
        assert!(!r.read_bit().unwrap());
        assert!(!r.read_bit().unwrap());
        assert!(r.read_bit().unwrap());
        assert!(!r.read_bit().unwrap());
        assert!(r.read_bit().unwrap());
    }

    #[test]
    fn read_bits_across_byte_boundary() {

        let data = [0x78u8, 0x56u8];
        let mut r = BitReader::from_bytes(&data);
        assert_eq!(r.read_bits(16).unwrap(), 0x5678);
    }

    #[test]
    fn align_to_dword_from_middle() {
        let data = [0xFFu8; 8];
        let mut r = BitReader::from_bytes(&data);
        r.skip(5);
        r.align_to_dword();
        assert_eq!(r.pos(), 32);
        r.skip(1);
        r.align_to_dword();
        assert_eq!(r.pos(), 64);
    }

    #[test]
    fn eof_returns_err() {
        let data = [0x00u8];
        let mut r = BitReader::from_bytes(&data);
        r.skip(8);
        assert!(r.read_bit().is_err());
    }

    #[test]
    fn vlc_build_and_decode_simple_tree() {

        let mut codes = [0u8; 16];
        let mut lens = [0u8; 16];
        codes[0] = 0b0;
        lens[0] = 1;
        codes[1] = 0b01;
        lens[1] = 2;

        for i in 0..16 {
            codes[i] = i as u8;
            lens[i] = 4;
        }
        let table = VlcTable::build(&codes, &lens).unwrap();

        let data = [0x5u8, 0x0, 0x0, 0x0];
        let mut r = BitReader::from_bytes(&data);
        let sym = table.decode_vlc(&mut r).unwrap();
        assert_eq!(sym, 5);
        assert_eq!(r.pos(), 4);
    }

    #[test]
    fn vlc_decode_short_code_at_eof_with_zero_padding() {

        let mut codes = [0u8; 16];
        let mut lens = [0u8; 16];
        codes[0] = 0b0;
        lens[0] = 1;
        codes[1] = 0b01;
        lens[1] = 2;
        codes[2] = 0b11;
        lens[2] = 2;
        let table = VlcTable::build(&codes, &lens).unwrap();

        let data = [0b1111_1110u8];
        let mut r = BitReader::new(&data, 1);
        assert_eq!(table.decode_vlc(&mut r).unwrap(), 0);
        assert_eq!(r.pos(), 1);

        let data = [0u8];
        let mut r = BitReader::new(&data, 0);
        assert_eq!(table.decode_vlc(&mut r).unwrap(), 0);
    }
}
