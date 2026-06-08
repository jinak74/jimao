const CRC32_POLYNOMIAL: u32 = 0xEDB88320;

static CRC32_TABLE: [u32; 256] = {
    let mut table: [u32; 256] = [0u32; 256];
    let mut i: usize = 0;
    while i < 256 {
        let mut crc: u32 = i as u32;
        let mut j: usize = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ CRC32_POLYNOMIAL;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

pub fn mix_hash(name: &str) -> i32 {
    let upper: Vec<u8> = name.bytes().map(|b| b.to_ascii_uppercase()).collect();
    crc_engine(&upper) as i32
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
    let upper: Vec<u8> = name.bytes().map(|b| b.to_ascii_uppercase()).collect();
    let len: usize = upper.len();
    let mut a: u32 = 0;
    let mut i: usize = 0;

    while i < len {
        let mut buffer: u32 = 0;
        for _j in 0..4 {
            buffer >>= 8;
            if i < len {
                buffer = buffer.wrapping_add((upper[i] as u32) << 24);
                i += 1;
            }
        }
        a = a.rotate_left(1).wrapping_add(buffer);
    }

    a as i32
}

pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, data)
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {

    let mut at = 0;
    while at < data.len() {
        let index: usize = ((crc ^ data[at] as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[index];
        at += 1;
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
