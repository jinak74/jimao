#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use crate::assets::error::AssetError;
use crate::assets::mix_crypto;
use crate::assets::mix_hash::mix_hash;
use crate::util::read_helpers::{read_u16_le, read_u32_le};

#[cfg(any(
    all(test, feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
mod external;
#[cfg(any(
    all(test, feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub use external::Reread;

const FLAG_ENCRYPTED: u16 = 0x0002;
const FLAG_CHECKSUM: u16 = 0x0001;
const CHECKSUM_SIZE: usize = 20;

const NEW_FORMAT_HEADER_SIZE: usize = 4;

const INDEX_ENTRY_SIZE: usize = 12;

const INDEX_HEADER_SIZE: usize = 6;

#[derive(Debug, Clone)]
pub struct MixEntry {

    pub id: i32,

    pub offset: u32,

    pub size: u32,
}

#[derive(Clone)]
pub struct MixArchive {

    entries: Vec<MixEntry>,

    body_offset: usize,
    body_size: usize,
    flags: u16,

    data: MixData,

    container_path: Option<Arc<Path>>,
}

#[derive(Clone)]
enum MixBytes {
    Owned(Arc<[u8]>),
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    Mapped(Arc<memmap2::Mmap>),

    #[cfg(any(
        all(test, feature = "wasm"),
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    External(Arc<external::ExternalMix>),
}

#[derive(Clone)]
struct MixData {
    bytes: MixBytes,
    start: usize,
    len: usize,
}

impl MixData {
    fn from_owned(data: Vec<u8>) -> Self {
        let bytes: Arc<[u8]> = data.into();
        let len = bytes.len();
        Self {
            bytes: MixBytes::Owned(bytes),
            start: 0,
            len,
        }
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn from_mapped(map: memmap2::Mmap) -> Self {
        let bytes = Arc::new(map);
        let len = bytes.len();
        Self {
            bytes: MixBytes::Mapped(bytes),
            start: 0,
            len,
        }
    }

    fn as_slice(&self) -> &[u8] {
        let bytes = match &self.bytes {
            MixBytes::Owned(data) => &data[..],
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            MixBytes::Mapped(map) => &map[..],

            #[cfg(any(
                all(test, feature = "wasm"),
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            MixBytes::External(_) => return &[],
        };
        &bytes[self.start..self.start + self.len]
    }

    fn subrange(&self, start: usize, end: usize) -> Option<Self> {
        if start > end || end > self.len {
            return None;
        }
        Some(Self {
            bytes: self.bytes.clone(),
            start: self.start + start,
            len: end - start,
        })
    }

    fn len(&self) -> usize {
        self.len
    }
}

#[derive(Clone)]
pub struct SharedBytes(MixData);

impl From<Arc<[u8]>> for SharedBytes {
    fn from(bytes: Arc<[u8]>) -> Self {
        let len = bytes.len();
        Self(MixData {
            bytes: MixBytes::Owned(bytes),
            start: 0,
            len,
        })
    }
}

impl SharedBytes {

    pub fn read_ahead(&self) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            if !matches!(self.0.bytes, MixBytes::Mapped(_)) {
                return;
            }
            let bytes = self.clone();

            let _ = std::thread::Builder::new()
                .name("asset-read-ahead".into())
                .spawn(move || {
                    let touched = bytes.chunks(4096).fold(0u8, |sum, page| sum ^ page[0]);
                    std::hint::black_box(touched);
                });
        }
    }
}

#[cfg(any(
    all(test, feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
impl SharedBytes {

    pub fn into_arc(self) -> Arc<[u8]> {
        if let MixBytes::Owned(bytes) = &self.0.bytes
            && self.0.start == 0
            && self.0.len == bytes.len()
        {
            return bytes.clone();
        }
        Arc::from(&*self)
    }
}

impl std::ops::Deref for SharedBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

impl MixArchive {

    pub fn from_bytes(data: Vec<u8>) -> Result<Self, AssetError> {
        Self::from_data(MixData::from_owned(data))
    }

    pub fn looks_like_mix(data: &[u8]) -> bool {
        Self::sniff(data).unwrap_or(false)
    }

    fn sniff(data: &[u8]) -> Option<bool> {
        let first_word: u16 = read_u16_le(data, 0)?;

        let index_header_at = if first_word == 0 {
            NEW_FORMAT_HEADER_SIZE
        } else {
            0
        };
        let file_count: u16 = read_u16_le(data, index_header_at)?;
        let body_size: u32 = read_u32_le(data, index_header_at + 2)?;

        if first_word == 0 && (read_u16_le(data, 2)? & FLAG_ENCRYPTED) != 0 {
            let min_header = NEW_FORMAT_HEADER_SIZE
                + mix_crypto::RSA_KEY_BLOCK_SIZE
                + mix_crypto::BLOWFISH_BLOCK_SIZE;
            return Some(data.len() >= min_header);
        }

        let index_bytes = (file_count as usize).checked_mul(INDEX_ENTRY_SIZE)?;
        let body_offset = (index_header_at + INDEX_HEADER_SIZE).checked_add(index_bytes)?;
        Some(Self::header_bounds_are_sane(data, body_offset, body_size))
    }

    fn from_data(data: MixData) -> Result<Self, AssetError> {
        let bytes = data.as_slice();

        let (Some(first_word), Some(second_word)) = (read_u16_le(bytes, 0), read_u16_le(bytes, 2))
        else {
            return Err(AssetError::InvalidMixHeader {
                reason: format!("File too small: {} bytes (need at least 4)", bytes.len()),
            });
        };
        let flags = if first_word == 0 { second_word } else { 0 };
        let (mut entries, body_offset, body_size) = if first_word == 0 {
            let is_encrypted: bool = (flags & FLAG_ENCRYPTED) != 0;

            if is_encrypted {
                Self::parse_encrypted_new_format(bytes)?
            } else {
                Self::parse_unencrypted_new_format(bytes)?
            }
        } else {

            Self::parse_old_format(bytes, first_word)?
        };
        entries.sort_by_key(|e| e.id);

        Ok(Self {
            entries,
            body_offset,
            body_size,
            flags,
            data,
            container_path: None,
        })
    }

    pub fn load(path: &Path) -> Result<Self, AssetError> {

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if let Some(file) = crate::util::file_system::external_file(path) {
            let len = usize::try_from(file.len()).map_err(|_| AssetError::InvalidMixHeader {
                reason: format!("File too large: {} bytes", file.len()),
            })?;
            let mut archive = Self::from_external(file, 0, len)?;
            archive.container_path = Some(Arc::from(path));
            return Ok(archive);
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let data = {
            let bytes = crate::util::file_system::read_shared(path)?;
            let len = bytes.len();
            MixData {
                bytes: MixBytes::Owned(bytes),
                start: 0,
                len,
            }
        };

        #[cfg(target_os = "wasi")]
        let data = MixData::from_owned(std::fs::read(path)?);
        #[cfg(not(any(
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            target_os = "wasi"
        )))]
        let data = {
            let file = File::open(path)?;

            let data = unsafe { memmap2::MmapOptions::new().map(&file)? };
            MixData::from_mapped(data)
        };
        let mut archive = Self::from_data(data)?;
        archive.container_path = Some(Arc::from(path));
        Ok(archive)
    }

    pub(super) fn container_path(&self) -> Option<&Path> {
        self.container_path.as_deref()
    }

    pub fn get_by_name(&self, name: &str) -> Option<&[u8]> {
        self.get_by_id(mix_hash(name))
    }

    fn entry_by_id(&self, id: i32) -> Option<&MixEntry> {
        let mut entries = self.entries.as_slice();
        loop {
            let mid = entries.len() / 2;
            let entry = entries.get(mid)?;
            match entry.id.cmp(&id) {
                std::cmp::Ordering::Less => entries = &entries[mid + 1..],
                std::cmp::Ordering::Greater => entries = &entries[..mid],
                std::cmp::Ordering::Equal => return Some(entry),
            }
        }
    }

    pub fn get_by_id(&self, id: i32) -> Option<&[u8]> {
        let entry = self.entry_by_id(id)?;
        #[cfg(any(
            all(test, feature = "wasm"),
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        if let MixBytes::External(external) = &self.data.bytes {
            return self.external_entry(external, entry);
        }
        let data = self.data.as_slice();

        let start = self.body_offset.checked_add(entry.offset as usize)?;
        let end = start.checked_add(entry.size as usize)?;

        if end > data.len() {
            return None;
        }

        Some(&data[start..end])
    }

    pub fn contains_id(&self, id: i32) -> bool {
        self.entry_by_id(id).is_some()
    }

    pub fn get_shared_by_id(&self, id: i32) -> Option<SharedBytes> {
        let entry = self.entry_by_id(id)?;
        #[cfg(any(
            all(test, feature = "wasm"),
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        if let MixBytes::External(external) = &self.data.bytes {
            return self.external_shared(external, entry).map(SharedBytes::from);
        }
        self.entry_view(entry).map(SharedBytes)
    }

    pub fn nested_archive_by_id(&self, id: i32) -> Result<Option<Self>, AssetError> {
        let Some(entry) = self.entry_by_id(id) else {
            return Ok(None);
        };
        let Some(data) = self.entry_view(entry) else {
            return Ok(None);
        };
        #[cfg(any(
            all(test, feature = "wasm"),
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        if let MixBytes::External(external) = &data.bytes {
            let mut archive = Self::external_nested(external, &data)?;
            archive.container_path.clone_from(&self.container_path);
            return Ok(Some(archive));
        }
        let mut archive = Self::from_data(data)?;
        archive.container_path.clone_from(&self.container_path);
        Ok(Some(archive))
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[MixEntry] {
        &self.entries
    }

    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    pub(crate) fn validate_complete_layout(
        &self,
        padding_byte_allowed: impl Fn(u8) -> bool,
    ) -> Result<(), AssetError> {
        let invalid = |reason: &str| AssetError::InvalidMixHeader {
            reason: reason.to_owned(),
        };
        if self.flags & !(FLAG_CHECKSUM | FLAG_ENCRYPTED) != 0 {
            return Err(invalid("Unsupported transfer MIX flags"));
        }
        let data = self.data.as_slice();
        let body_end = self
            .body_offset
            .checked_add(self.body_size)
            .filter(|&end| end <= data.len())
            .ok_or_else(|| invalid("Invalid transfer MIX body length"))?;
        let checksum_size = if self.flags & FLAG_CHECKSUM != 0 {
            CHECKSUM_SIZE
        } else {
            0
        };
        if data.len().checked_sub(body_end) != Some(checksum_size) {
            return Err(invalid("Unreferenced transfer MIX trailer"));
        }
        let body = &data[self.body_offset..body_end];

        if checksum_size != 0 && crate::util::sha1::sha1_bytes(body).as_slice() != &data[body_end..]
        {
            return Err(invalid("Transfer MIX checksum mismatch"));
        }
        if self.entries.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err(invalid("Duplicate transfer MIX file IDs"));
        }
        let mut ranges: Vec<_> = self.entries.iter().collect();
        ranges.sort_by_key(|entry| entry.offset);
        let padding_is_valid = |start: usize, end: usize| {

            start == end
                || (start.checked_next_multiple_of(16) == Some(end)
                    && body[start..end]
                        .iter()
                        .all(|&byte| padding_byte_allowed(byte)))
        };
        let mut cursor = 0usize;
        for entry in ranges {
            let start = entry.offset as usize;
            let end = start
                .checked_add(entry.size as usize)
                .filter(|&end| end <= body.len())
                .ok_or_else(|| invalid("Transfer MIX entry exceeds its body"))?;
            if entry.size == 0 || start < cursor || !padding_is_valid(cursor, start) {
                return Err(invalid("Overlapping or unreferenced transfer MIX data"));
            }
            cursor = end;
        }
        if !padding_is_valid(cursor, body.len()) {
            return Err(invalid("Unreferenced transfer MIX body tail"));
        }
        Ok(())
    }

    fn parse_encrypted_new_format(
        data: &[u8],
    ) -> Result<(Vec<MixEntry>, usize, usize), AssetError> {

        let encrypted_start: usize = NEW_FORMAT_HEADER_SIZE + mix_crypto::RSA_KEY_BLOCK_SIZE;
        let Some((rsa_block, encrypted)) = data
            .get(NEW_FORMAT_HEADER_SIZE..)
            .and_then(|rest| rest.split_at_checked(mix_crypto::RSA_KEY_BLOCK_SIZE))
        else {
            return Err(AssetError::InvalidMixHeader {
                reason: format!(
                    "File too small for RSA key block: {} bytes (need at least {})",
                    data.len(),
                    encrypted_start
                ),
            });
        };

        let blowfish_key: [u8; 56] = mix_crypto::extract_blowfish_key(rsa_block)?;

        let Some(mut first_block) = encrypted
            .first_chunk::<{ mix_crypto::BLOWFISH_BLOCK_SIZE }>()
            .copied()
        else {
            return Err(AssetError::InvalidMixHeader {
                reason: "File too small for encrypted index header".to_string(),
            });
        };
        mix_crypto::blowfish_decrypt_ecb(&blowfish_key, &mut first_block)?;

        let [count_0, count_1, size_0, size_1, size_2, size_3, ..] = first_block;
        let file_count = u16::from_le_bytes([count_0, count_1]);
        let body_size = u32::from_le_bytes([size_0, size_1, size_2, size_3]) as usize;

        let total_index_bytes: usize = INDEX_HEADER_SIZE + file_count as usize * INDEX_ENTRY_SIZE;

        let encrypted_size: usize = total_index_bytes.div_ceil(mix_crypto::BLOWFISH_BLOCK_SIZE)
            * mix_crypto::BLOWFISH_BLOCK_SIZE;

        let Some(encrypted_index) = encrypted.get(..encrypted_size) else {
            return Err(AssetError::InvalidMixHeader {
                reason: format!(
                    "File too small for encrypted index: {} bytes (need {})",
                    data.len(),
                    encrypted_start + encrypted_size
                ),
            });
        };
        let mut decrypted_index: Vec<u8> = encrypted_index.to_vec();
        mix_crypto::blowfish_decrypt_ecb(&blowfish_key, &mut decrypted_index)?;

        let entries: Vec<MixEntry> =
            Self::parse_entries(&decrypted_index, INDEX_HEADER_SIZE, file_count)?;

        let body_offset: usize = encrypted_start + encrypted_size;

        Ok((entries, body_offset, body_size))
    }

    fn parse_unencrypted_new_format(
        data: &[u8],
    ) -> Result<(Vec<MixEntry>, usize, usize), AssetError> {
        let (Some(file_count), Some(body_size)) = (
            read_u16_le(data, NEW_FORMAT_HEADER_SIZE),
            read_u32_le(data, NEW_FORMAT_HEADER_SIZE + 2),
        ) else {
            return Err(AssetError::InvalidMixHeader {
                reason: "File too small for new-format unencrypted header".to_string(),
            });
        };
        let body_size = body_size as usize;

        let index_start: usize = NEW_FORMAT_HEADER_SIZE + INDEX_HEADER_SIZE;
        let index_end: usize = index_start + file_count as usize * INDEX_ENTRY_SIZE;

        if data.len() < index_end {
            return Err(AssetError::InvalidMixHeader {
                reason: format!(
                    "File too small for {} index entries: need {} bytes",
                    file_count, index_end
                ),
            });
        }

        let entries: Vec<MixEntry> = Self::parse_entries(data, index_start, file_count)?;
        let body_offset: usize = index_end;

        Ok((entries, body_offset, body_size))
    }

    fn parse_old_format(
        data: &[u8],
        file_count: u16,
    ) -> Result<(Vec<MixEntry>, usize, usize), AssetError> {

        let Some(body_size) = read_u32_le(data, 2) else {
            return Err(AssetError::InvalidMixHeader {
                reason: "File too small for old-header MIX header".to_string(),
            });
        };
        let body_size = body_size as usize;

        let index_start: usize = INDEX_HEADER_SIZE;
        let index_end: usize = index_start + file_count as usize * INDEX_ENTRY_SIZE;

        if data.len() < index_end {
            return Err(AssetError::InvalidMixHeader {
                reason: format!(
                    "File too small for {} old-header index entries: need {} bytes",
                    file_count, index_end
                ),
            });
        }

        let entries: Vec<MixEntry> = Self::parse_entries(data, index_start, file_count)?;
        let body_offset: usize = index_end;

        Ok((entries, body_offset, body_size))
    }

    fn parse_entries(
        data: &[u8],
        start: usize,
        file_count: u16,
    ) -> Result<Vec<MixEntry>, AssetError> {
        let Some(table) = data.get(start..).and_then(|index| {
            index
                .as_chunks::<INDEX_ENTRY_SIZE>()
                .0
                .get(..file_count as usize)
        }) else {
            return Err(AssetError::InvalidMixHeader {
                reason: format!(
                    "Index of {} entries at {} extends past data ({})",
                    file_count,
                    start,
                    data.len()
                ),
            });
        };

        Ok(table
            .iter()
            .map(
                |&[
                    id_0,
                    id_1,
                    id_2,
                    id_3,
                    at_0,
                    at_1,
                    at_2,
                    at_3,
                    len_0,
                    len_1,
                    len_2,
                    len_3,
                ]| {
                    MixEntry {
                        id: i32::from_le_bytes([id_0, id_1, id_2, id_3]),
                        offset: u32::from_le_bytes([at_0, at_1, at_2, at_3]),
                        size: u32::from_le_bytes([len_0, len_1, len_2, len_3]),
                    }
                },
            )
            .collect())
    }

    fn header_bounds_are_sane(data: &[u8], body_offset: usize, body_size: u32) -> bool {
        if body_offset > data.len() {
            return false;
        }
        body_size as usize <= data.len().saturating_sub(body_offset)
    }

    fn entry_view(&self, entry: &MixEntry) -> Option<MixData> {
        let start = self.body_offset.checked_add(entry.offset as usize)?;
        let end = start.checked_add(entry.size as usize)?;
        if end > self.data.len() {
            return None;
        }
        self.data.subrange(start, end)
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn encrypted_index_discards_each_rsa_blocks_high_byte() {

        let mut archive = vec![0, 0, 2, 0];
        let mut key_block = [0; 80];
        key_block[0] = 2;
        key_block[40] = 1;
        archive.extend_from_slice(&key_block);
        archive.extend_from_slice(&[
            0x21, 0x20, 0xf1, 0x93, 0x17, 0x54, 0x51, 0xba, 0x43, 0x5f, 0xd8, 0x94, 0xf8, 0xc5,
            0x33, 0xbc, 0xbe, 0x16, 0x3b, 0x8b, 0x09, 0x96, 0x1f, 0x21,
        ]);
        archive.extend_from_slice(b"ok");

        let archive = MixArchive::from_bytes(archive).unwrap();
        assert_eq!(archive.get_by_id(42), Some(b"ok".as_slice()));
    }

    #[test]
    fn a_repeated_id_resolves_to_the_midpoint_the_native_probe_finds() {
        let mut entries = vec![MixEntry {
            id: 7,
            offset: 6,
            size: 2,
        }];
        entries.extend((0..4).map(|index| MixEntry {
            id: 42,
            offset: index * 2,
            size: 2,
        }));
        entries.sort_by_key(|entry| entry.id);
        let archive = MixArchive {
            entries,
            body_offset: 0,
            body_size: 8,
            flags: 0,
            data: MixData::from_owned(b"aabbccdd".to_vec()),
            container_path: None,
        };

        assert_eq!(archive.get_by_id(42), Some(b"bb".as_slice()));
        assert_eq!(archive.get_by_id(7), Some(b"dd".as_slice()));
        assert!(archive.contains_id(42));
        assert!(!archive.contains_id(43));
    }
}
