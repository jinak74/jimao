#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::sync::atomic::{AtomicU64, Ordering};

use crate::util::read_helpers::read_u32_le;

const IDX_HEADER_SIZE: usize = 12;

const IDX_ENTRY_SIZE_V1: usize = 32;

#[cfg(all(test, tests_assets))]
#[path = "audio_bag_native_tests.rs"]
mod native_tests;
const IDX_ENTRY_SIZE_V2: usize = 36;

const FLAG_STEREO: u32 = 0x01;
const FLAG_16BIT: u32 = 0x04;
const FLAG_IMA_ADPCM: u32 = 0x08;

#[derive(Debug, Clone)]
pub struct AudioBagEntry {

    pub name: String,

    pub offset: u32,

    pub size: u32,

    pub sample_rate: u32,

    pub flags: u32,

    pub chunk_size: u32,
}

impl AudioBagEntry {
    pub fn is_stereo(&self) -> bool {
        self.flags & FLAG_STEREO != 0
    }
    pub fn is_16bit(&self) -> bool {
        self.flags & FLAG_16BIT != 0
    }
    pub fn is_ima_adpcm(&self) -> bool {
        self.flags & FLAG_IMA_ADPCM != 0
    }
    pub fn channels(&self) -> u16 {
        if self.is_stereo() { 2 } else { 1 }
    }
}

pub struct BagAudio {

    pub samples_i16: Vec<i16>,

    pub sample_rate: u32,

    pub channels: u16,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
type BagFile = Vec<u8>;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
type BagFile = crate::assets::mix_archive::Reread;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub type SampleBytes<'a> = &'a [u8];

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub type SampleBytes<'a> = crate::assets::mix_archive::SharedBytes;

pub struct AudioIndex {

    id: u64,

    entries: Vec<AudioBagEntry>,

    bag_data: Vec<BagFile>,

    entry_bags: Vec<usize>,
    layout: IndexLayout,
}

#[derive(Clone, Copy)]
enum IndexLayout {
    Stock,
    Ares,
}

impl AudioIndex {

    pub fn from_idx_bag(idx_data: &[u8], bag_data: Vec<u8>) -> Option<Self> {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let bag_data = BagFile::from(std::sync::Arc::<[u8]>::from(bag_data));
        Self::parse(idx_data, bag_data, IndexLayout::Stock)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn from_ares_idx_bag(idx_data: &[u8], bag_data: Vec<u8>) -> Option<Self> {
        Self::parse(idx_data, bag_data, IndexLayout::Ares)
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn from_idx_reread(idx_data: &[u8], bag: BagFile) -> Option<Self> {
        Self::parse(idx_data, bag, IndexLayout::Stock)
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn from_ares_idx_reread(idx_data: &[u8], bag: BagFile) -> Option<Self> {
        Self::parse(idx_data, bag, IndexLayout::Ares)
    }

    fn parse(idx_data: &[u8], bag_data: BagFile, layout: IndexLayout) -> Option<Self> {
        let (Some(first_word), Some(version), Some(entry_count), Some(table)) = (
            read_u32_le(idx_data, 0),
            read_u32_le(idx_data, 4),
            read_u32_le(idx_data, 8),
            idx_data.get(IDX_HEADER_SIZE..),
        ) else {
            log::warn!("AudioIndex: idx too short ({} bytes)", idx_data.len());
            return None;
        };
        let entry_count = entry_count as usize;
        let entry_size = match layout {
            IndexLayout::Stock => match version {
                1 => IDX_ENTRY_SIZE_V1,
                2 => IDX_ENTRY_SIZE_V2,
                _ => {
                    log::warn!("AudioIndex: unsupported version {version} (expected 1 or 2)");
                    return None;
                }
            },

            IndexLayout::Ares if first_word == 1 => IDX_ENTRY_SIZE_V1,
            IndexLayout::Ares => IDX_ENTRY_SIZE_V2,
        };

        let Some(table) = entry_count
            .checked_mul(entry_size)
            .and_then(|table_size| table.get(..table_size))
        else {
            log::warn!(
                "AudioIndex: truncated idx ({} bytes for {} entries of {})",
                idx_data.len(),
                entry_count,
                entry_size
            );
            return None;
        };

        let mut entries = table
            .chunks_exact(entry_size)
            .map(|entry| {
                let (name_bytes, fields) = entry.split_first_chunk::<16>()?;
                let name_end = name_bytes.iter().position(|&b| b == 0).unwrap_or(16);
                let name =
                    String::from_utf8_lossy(name_bytes.get(..name_end)?).to_ascii_uppercase();
                Some(AudioBagEntry {
                    name,
                    offset: read_u32_le(fields, 0)?,
                    size: read_u32_le(fields, 4)?,
                    sample_rate: read_u32_le(fields, 8)?,
                    flags: read_u32_le(fields, 12)?,

                    chunk_size: read_u32_le(fields, 16).unwrap_or(0),
                })
            })
            .collect::<Option<Vec<AudioBagEntry>>>()?;

        entries.sort_by(|a, b| a.name.cmp(&b.name));

        log::info!(
            "AudioIndex: loaded {} entries, bag size {} bytes",
            entries.len(),
            bag_data.len()
        );
        Some(Self {
            id: next_index_id(),
            entries,
            bag_data: vec![bag_data],
            entry_bags: vec![0; entry_count],
            layout,
        })
    }

    pub(crate) fn merge_ares(bags: impl IntoIterator<Item = Self>) -> Self {
        let bags: Vec<Self> = bags.into_iter().collect();
        let mut files = Vec::with_capacity(bags.len());
        let mut winners = std::collections::BTreeMap::new();
        for bag in bags {
            let first_file = files.len();
            files.extend(bag.bag_data);
            for (entry, file) in bag.entries.into_iter().zip(bag.entry_bags) {
                winners.insert(entry.name.clone(), (entry, first_file + file));
            }
        }
        let (entries, entry_bags) = winners.into_values().unzip();
        Self {
            id: next_index_id(),
            entries,
            entry_bags,
            bag_data: files,
            layout: IndexLayout::Ares,
        }
    }

    pub fn get(&self, name: &str) -> Option<(&AudioBagEntry, SampleBytes<'_>)> {

        if matches!(self.layout, IndexLayout::Ares) {
            return self.sample_at(self.find_sample_index(name)?);
        }

        if let Some(index) = self.find_sample_index(name) {
            return self.sample_at(index);
        }

        if !name.contains('.')
            && let Some(index) = self.find_sample_suffix(name, b".AUD")
        {
            return self.sample_at(index);
        }

        if let Some(stem) = name
            .strip_suffix(".aud")
            .or_else(|| name.strip_suffix(".AUD"))
            && let Some(index) = self.find_sample_index(stem)
        {
            return self.sample_at(index);
        }
        None
    }

    pub fn find_sample_index(&self, name: &str) -> Option<usize> {
        self.find_sample_suffix(name, b"")
    }

    fn find_sample_suffix(&self, name: &str, suffix: &[u8]) -> Option<usize> {
        self.entries
            .binary_search_by(|entry| cmp_stored_to_upper_suffix(&entry.name, name, suffix))
            .ok()
    }

    fn sample_at(&self, idx: usize) -> Option<(&AudioBagEntry, SampleBytes<'_>)> {
        let entry = &self.entries[idx];
        let start = entry.offset as usize;
        let end = start.checked_add(entry.size as usize)?;
        let bag = &self.bag_data[self.entry_bags[idx]];
        if end > bag.len() {
            log::warn!(
                "AudioIndex: entry '{}' overflows bag (offset={}, size={}, bag_len={})",
                entry.name,
                entry.offset,
                entry.size,
                bag.len()
            );
            return None;
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            Some((entry, &bag[start..end]))
        }

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            Some((entry, bag.read_range(start, entry.size as usize)?))
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[AudioBagEntry] {
        &self.entries
    }

    pub fn names_with_prefix(&self, prefix: &str) -> Vec<&str> {
        let start = self
            .entries
            .partition_point(|entry| stored_before_prefix(&entry.name, prefix));
        let mut names = Vec::new();
        for entry in &self.entries[start..] {
            if !starts_with_ascii_upper(&entry.name, prefix) {
                break;
            }
            names.push(entry.name.as_str());
        }
        names
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn cmp_stored_to_upper_suffix(stored: &str, query: &str, suffix: &[u8]) -> std::cmp::Ordering {
    let stored = stored.as_bytes();
    let query = query.as_bytes();
    let virtual_len = query.len() + suffix.len();
    let compared = stored.len().min(virtual_len);
    for index in 0..compared {
        let byte = if index < query.len() {
            query[index].to_ascii_uppercase()
        } else {
            suffix[index - query.len()]
        };
        match stored[index].cmp(&byte) {
            std::cmp::Ordering::Equal => {}
            other => return other,
        }
    }
    stored.len().cmp(&virtual_len)
}

fn stored_before_prefix(stored: &str, prefix: &str) -> bool {
    let stored = stored.as_bytes();
    let prefix = prefix.as_bytes();
    let compared = stored.len().min(prefix.len());
    for index in 0..compared {
        match stored[index].cmp(&prefix[index].to_ascii_uppercase()) {
            std::cmp::Ordering::Less => return true,
            std::cmp::Ordering::Greater => return false,
            std::cmp::Ordering::Equal => {}
        }
    }
    stored.len() < prefix.len()
}

fn starts_with_ascii_upper(stored: &str, prefix: &str) -> bool {
    let stored = stored.as_bytes();
    let prefix = prefix.as_bytes();
    stored.len() >= prefix.len()
        && stored
            .iter()
            .zip(prefix)
            .all(|(&stored, &prefix)| stored == prefix.to_ascii_uppercase())
}

fn next_index_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub fn decode_bag_audio(entry: &AudioBagEntry, data: &[u8]) -> Option<BagAudio> {
    if data.is_empty() {
        return None;
    }

    let samples_i16 = if entry.is_ima_adpcm() {

        super::ima_adpcm::decode_blocks(data, entry.channels(), entry.chunk_size)
    } else {

        let bits = if entry.is_16bit() { 16 } else { 8 };
        let mut cursor = super::wav_file::WavPcmCursor::pcm(bits)?;
        let mut samples = Vec::with_capacity(data.len());
        while cursor.decode_next(data, &mut samples) {}
        samples
    };

    Some(BagAudio {
        samples_i16,
        sample_rate: entry.sample_rate,
        channels: entry.channels(),
    })
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {

    pub fn build_idx(entries: &[(&str, u32, u32, u32, u32)]) -> Vec<u8> {
        let mut idx = Vec::with_capacity(entries.len());
        idx.extend_from_slice(&0x41424147u32.to_le_bytes());
        idx.extend_from_slice(&2u32.to_le_bytes());
        idx.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for &(name, offset, size, rate, flags) in entries {
            let mut name_buf = [0u8; 16];
            let name_bytes = name.as_bytes();
            let copy_len = name_bytes.len().min(15);
            name_buf[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
            idx.extend_from_slice(&name_buf);
            idx.extend_from_slice(&offset.to_le_bytes());
            idx.extend_from_slice(&size.to_le_bytes());
            idx.extend_from_slice(&rate.to_le_bytes());
            idx.extend_from_slice(&flags.to_le_bytes());
            idx.extend_from_slice(&0u32.to_le_bytes());
        }
        idx
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::test_support::build_idx;
    use super::*;

    #[test]
    fn test_bad_version() {
        let mut idx = build_idx(&[]);

        idx[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert!(AudioIndex::from_idx_bag(&idx, vec![]).is_none());
    }

    #[test]
    fn test_case_insensitive_lookup() {
        let idx = build_idx(&[
            ("igisea", 0, 2, 22050, 0x00),
        ]);
        let bag = vec![128, 192];
        let index = AudioIndex::from_idx_bag(&idx, bag).expect("should parse");

        assert!(index.get("igisea").is_some());
        assert!(index.get("IGISEA").is_some());
        assert!(index.get("IgiSea").is_some());
        assert!(index.get("notfound").is_none());
    }

    #[test]
    fn test_decode_pcm_16bit() {
        let entry = AudioBagEntry {
            name: "TEST".into(),
            offset: 0,
            size: 4,
            sample_rate: 22050,
            flags: FLAG_16BIT,
            chunk_size: 0,
        };
        let data: &[u8] = &[0x00, 0x40, 0x00, 0xC0];
        let audio = decode_bag_audio(&entry, data).expect("should decode");
        assert_eq!(audio.samples_i16.len(), 2);
        assert_eq!(audio.samples_i16[0], 16384);
        assert_eq!(audio.samples_i16[1], -16384);
        assert_eq!(audio.channels, 1);
    }

    #[test]
    fn test_decode_pcm_8bit() {
        let entry = AudioBagEntry {
            name: "TEST".into(),
            offset: 0,
            size: 3,
            sample_rate: 22050,
            flags: 0,
            chunk_size: 0,
        };
        let data: &[u8] = &[128, 255, 0];
        let audio = decode_bag_audio(&entry, data).expect("should decode");
        assert_eq!(audio.samples_i16.len(), 3);
        assert_eq!(audio.samples_i16[0], 0);
        assert_eq!(audio.samples_i16[1], 127 * 256);
        assert_eq!(audio.samples_i16[2], -128 * 256);
    }

    #[test]
    fn test_bag_overflow_returns_none() {
        let idx = build_idx(&[
            ("overflow", 0, 100, 22050, 0x00),
        ]);
        let bag = vec![0, 0];
        let index = AudioIndex::from_idx_bag(&idx, bag).expect("should parse");
        assert!(index.get("overflow").is_none());
    }

    const RETAIL_IDX_HEADER: [u8; 12] = [
        0x47, 0x41, 0x42, 0x41, 0x02, 0x00, 0x00, 0x00, 0xed, 0x08, 0x00, 0x00,
    ];

    const RETAIL_ENTRIES: [[u8; 36]; 4] = [

        [
            0x61, 0x62, 0x69, 0x72, 0x6a, 0x30, 0x31, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x16, 0x9b, 0xb3, 0x00, 0x34, 0x38, 0x00, 0x00, 0x22, 0x56, 0x00, 0x00,
            0x0c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
        ],

        [
            0x67, 0x72, 0x65, 0x78, 0x73, 0x65, 0x6c, 0x62, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x84, 0xc8, 0x6b, 0x00, 0xfc, 0xa0, 0x00, 0x00, 0x22, 0x56, 0x00, 0x00,
            0x0d, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00,
        ],

        [
            0x69, 0x63, 0x72, 0x61, 0x6c, 0x6f, 0x6f, 0x70, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x08, 0x5d, 0x04, 0x00, 0xde, 0x40, 0x00, 0x00, 0x22, 0x56, 0x00, 0x00,
            0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],

        [
            0x75, 0x73, 0x63, 0x6f, 0x6c, 0x6f, 0x31, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x2e, 0xb6, 0x7b, 0x00, 0xdc, 0xba, 0x04, 0x00, 0x22, 0x56, 0x00, 0x00,
            0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    ];

    fn retail_idx_slice() -> Vec<u8> {
        let mut idx = RETAIL_IDX_HEADER.to_vec();
        idx[8..12].copy_from_slice(&(RETAIL_ENTRIES.len() as u32).to_le_bytes());
        for entry in &RETAIL_ENTRIES {
            idx.extend_from_slice(entry);
        }
        idx
    }

    #[test]
    fn retail_v2_index_parses_with_the_36_byte_stride() {
        let index = AudioIndex::from_idx_bag(&retail_idx_slice(), Vec::new())
            .expect("retail v2 header must parse");
        assert_eq!(index.len(), RETAIL_ENTRIES.len());

        let by_name = |n: &str| {
            index
                .entries()
                .iter()
                .find(|e| e.name == n)
                .unwrap_or_else(|| panic!("missing {n}"))
        };

        let abirj = by_name("ABIRJ01A");
        assert_eq!((abirj.offset, abirj.size), (11_770_646, 14_388));
        assert_eq!(abirj.sample_rate, 22_050);
        assert_eq!(abirj.chunk_size, 512);
        assert!(abirj.is_ima_adpcm() && abirj.is_16bit() && !abirj.is_stereo());

        assert_eq!(abirj.size % abirj.chunk_size, 52);

        let grex = by_name("GREXSELB");
        assert_eq!(grex.chunk_size, 1024, "stereo IMA doubles the stride");
        assert!(grex.is_ima_adpcm() && grex.is_stereo());
        assert_eq!(grex.channels(), 2);

        let icra = by_name("ICRALOOP");
        assert!(!icra.is_ima_adpcm() && icra.is_16bit() && !icra.is_stereo());
        assert_eq!(icra.chunk_size, 0, "raw PCM carries no block stride");

        let usc = by_name("USCOLO1");
        assert!(!usc.is_ima_adpcm() && usc.is_16bit() && usc.is_stereo());
        assert_eq!(usc.chunk_size, 0);

        let names: Vec<&str> = index.entries().iter().map(|e| e.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
    }

    const ABIRJ01A_TAIL_BLOCK: &[u8] = &[
        0xf8, 0xff, 0x01, 0x00, 0x17, 0xbc, 0x33, 0xa1, 0x1b, 0x00, 0x90, 0x3a, 0xb5, 0x2c, 0x92,
        0x10, 0xb2, 0x9c, 0x32, 0xb3, 0x2d, 0x21, 0xcb, 0x79, 0xa1, 0x0a, 0x31, 0xc0, 0x1a, 0x23,
        0xbb, 0x4b, 0xb2, 0x1b, 0x13, 0x11, 0xd9, 0x39, 0x92, 0xa9, 0x30, 0x90, 0x0a, 0x11, 0x11,
        0x1a, 0x91, 0x09, 0x11, 0x09, 0x00, 0x00,
    ];

    #[test]
    fn retail_ima_entry_decodes_through_the_shared_block_decoder() {

        let entry = AudioBagEntry {
            name: "ABIRJ01A".into(),
            offset: 0,
            size: ABIRJ01A_TAIL_BLOCK.len() as u32,
            sample_rate: 22_050,
            flags: 12,
            chunk_size: 512,
        };
        let audio = decode_bag_audio(&entry, ABIRJ01A_TAIL_BLOCK).expect("should decode");
        assert_eq!(audio.channels, 1);
        assert_eq!(audio.sample_rate, 22_050);
        assert_eq!(audio.samples_i16.len(), 97);
        assert_eq!(audio.samples_i16[0], -8, "preamble predictor is sample 0");
        assert_eq!(
            audio.samples_i16,
            crate::assets::ima_adpcm::decode_blocks(ABIRJ01A_TAIL_BLOCK, 1, 512)
        );
    }
}
