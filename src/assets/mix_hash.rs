const CRC32_POLYNOMIAL: u32 = 0xEDB88320;

static CRC32_SLICES: [[u32; 256]; 4] = {
    let mut slices = [[0u32; 256]; 4];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0usize;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ CRC32_POLYNOMIAL;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        slices[0][i] = crc;
        i += 1;
    }
    let mut i = 0usize;
    while i < 256 {
        let mut crc = slices[0][i];
        let mut slice = 1usize;
        while slice < 4 {
            crc = slices[0][(crc & 0xFF) as usize] ^ (crc >> 8);
            slices[slice][i] = crc;
            slice += 1;
        }
        i += 1;
    }
    slices
};

pub fn mix_hash(name: &str) -> i32 {
    let bytes = name.as_bytes();
    let mut crc = 0xFFFF_FFFF;
    let mut block = [0u8; 64];
    let mut offset = 0usize;
    while offset < bytes.len() {
        let count = (bytes.len() - offset).min(block.len());
        for (slot, &byte) in block[..count].iter_mut().zip(&bytes[offset..offset + count]) {
            *slot = byte.to_ascii_uppercase();
        }
        crc = crc32_update(crc, &block[..count]);
        offset += count;
    }
    let residue = bytes.len() % 4;
    if residue != 0 {
        let fill = bytes[bytes.len() - residue].to_ascii_uppercase();
        crc = crc32_step(crc, residue as u8);
        let mut padded = residue + 1;
        while padded < 4 {
            crc = crc32_step(crc, fill);
            padded += 1;
        }
    }
    !crc as i32
}

pub fn crc_engine(data: &[u8]) -> u32 {
    let mut crc = crc32_update(0xFFFF_FFFF, data);
    let residue = data.len() % 4;
    if residue != 0 {
        let fill_char = data[data.len() - residue];

        crc = crc32_update(crc, &[residue as u8]);
        let mut padded = residue + 1;
        while padded < 4 {
            crc = crc32_update(crc, &[fill_char]);
            padded += 1;
        }
    }
    !crc
}

pub fn westwood_hash(name: &str) -> i32 {
    let mut bytes = name.bytes().map(|byte| byte.to_ascii_uppercase());
    let mut a: u32 = 0;
    loop {
        let mut buffer: u32 = 0;
        let mut consumed = false;
        for _ in 0..4 {
            buffer >>= 8;
            if let Some(byte) = bytes.next() {
                buffer = buffer.wrapping_add(u32::from(byte) << 24);
                consumed = true;
            }
        }
        if !consumed {
            break;
        }
        a = a.rotate_left(1).wrapping_add(buffer);
    }
    a as i32
}

pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, data)
}

fn crc32_step(crc: u32, byte: u8) -> u32 {
    let index = ((crc ^ u32::from(byte)) & 0xFF) as usize;
    (crc >> 8) ^ CRC32_SLICES[0][index]
}

fn crc32_update(mut crc: u32, mut data: &[u8]) -> u32 {
    while let Some((word, rest)) = data.split_first_chunk::<4>() {
        let word = u32::from_le_bytes(*word) ^ crc;
        crc = CRC32_SLICES[3][(word & 0xFF) as usize]
            ^ CRC32_SLICES[2][((word >> 8) & 0xFF) as usize]
            ^ CRC32_SLICES[1][((word >> 16) & 0xFF) as usize]
            ^ CRC32_SLICES[0][(word >> 24) as usize];
        data = rest;
    }
    for &byte in data {
        crc = crc32_step(crc, byte);
    }
    crc
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn test_crc32_known_value() {

        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }

    #[test]
    fn crc_engine_matches_native_execution() {

        assert_eq!(crc_engine(b"Network"), 0x70CA_A741);
        assert_eq!(crc_engine(b"RandomMap"), 0x1597_B573);
    }

    #[test]
    fn test_mix_hash_case_insensitive() {
        assert_eq!(mix_hash("rules.ini"), mix_hash("RULES.INI"));
        assert_eq!(mix_hash("Local.Mix"), mix_hash("LOCAL.MIX"));
    }

    #[test]
    fn crc_engine_hashes_the_padding_after_the_data() {

        assert_eq!(crc_engine(b"RULES.INI"), crc32(b"RULES.INI\x01II"));

        assert_eq!(crc_engine(b"AB"), crc32(b"AB\x02A"));

        assert_eq!(crc_engine(b"CONQUER.MIX"), crc32(b"CONQUER.MIX\x03"));

        assert_eq!(crc_engine(b"SNOW.MIX"), crc32(b"SNOW.MIX"));
    }
}
