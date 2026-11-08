#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::HashMap;

use crate::assets::mix_hash::mix_hash;

#[derive(Debug, Clone)]
pub struct XccEntry {

    pub filename: String,

    pub description: String,
}

pub struct XccDatabase {
    entries: Vec<XccEntry>,
    folded_name: HashMap<String, usize>,
}

pub const DEFAULT_XCC_DATABASE_PATH: &str =
    r"C:\Program Files (x86)\XCC\Utilities\global mix database.dat";

pub const XCC_DATABASE_PATH_ENV: &str = "XCC_DATABASE_PATH";

impl XccDatabase {

    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let Some((count, _)) = data.split_first_chunk::<4>() else {
            return Err("XCC database too small (< 4 bytes)".to_string());
        };

        let count = u32::from_le_bytes(*count) as usize;

        let mut entries = Vec::with_capacity(count.min(data.len() / 2));
        let mut pos: usize = 4;

        for i in 0..count {
            let filename = read_null_terminated(data, &mut pos).ok_or_else(|| {
                format!("XCC database: unexpected end reading filename at entry {i}")
            })?;
            let description = read_null_terminated(data, &mut pos).ok_or_else(|| {
                format!("XCC database: unexpected end reading description at entry {i}")
            })?;
            entries.push(XccEntry {
                filename,
                description,
            });
        }

        while pos < data.len() {
            let Some(filename) = read_null_terminated(data, &mut pos) else {
                break;
            };
            let Some(description) = read_null_terminated(data, &mut pos) else {
                break;
            };
            entries.push(XccEntry {
                filename,
                description,
            });
        }

        log::info!(
            "XCC database loaded: {} entries ({} declared + {} extra)",
            entries.len(),
            count,
            entries.len().saturating_sub(count),
        );

        let mut folded_name = HashMap::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            folded_name
                .entry(entry.filename.to_ascii_uppercase())
                .or_insert(index);
        }

        Ok(Self {
            entries,
            folded_name,
        })
    }

    pub fn load_from_disk() -> Result<Self, String> {
        let path = std::env::var(XCC_DATABASE_PATH_ENV)
            .unwrap_or_else(|_| DEFAULT_XCC_DATABASE_PATH.to_string());

        let data = crate::util::file_system::read(&path)
            .map_err(|e| format!("Cannot read XCC database at '{}': {}", path, e))?;

        Self::from_bytes(&data)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[XccEntry] {
        &self.entries
    }

    pub fn build_hash_dictionary(&self) -> Vec<(String, i32)> {
        let mut rows: Vec<(i32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (mix_hash(&entry.filename), index))
            .collect();
        rows.sort_by_key(|row| row.0);
        rows.dedup_by_key(|row| row.0);
        rows.into_iter()
            .map(|(hash, index)| (self.entries[index].filename.clone(), hash))
            .collect()
    }

    pub fn find(&self, filename: &str) -> Option<&XccEntry> {
        let index = crate::util::native_string::with_ascii_uppercase(filename, |key| {
            self.folded_name.get(key).copied()
        })?;
        self.entries.get(index)
    }

    pub fn by_extension(&self, ext: &str) -> Vec<&XccEntry> {
        let bare = ext.strip_prefix('.').unwrap_or(ext);
        self.entries
            .iter()
            .filter(|entry| filename_has_extension(&entry.filename, bare))
            .collect()
    }
}

fn filename_has_extension(name: &str, bare: &str) -> bool {
    let name = name.as_bytes();
    let bare = bare.as_bytes();
    let Some(dot) = name.len().checked_sub(bare.len().saturating_add(1)) else {
        return false;
    };
    name[dot] == b'.' && name[dot + 1..].eq_ignore_ascii_case(bare)
}

fn read_null_terminated(data: &[u8], pos: &mut usize) -> Option<String> {
    if *pos >= data.len() {
        return None;
    }
    let start = *pos;
    let end = data[start..].iter().position(|&b| b == 0)?;
    let s = String::from_utf8_lossy(&data[start..start + end]).into_owned();
    *pos = start + end + 1;
    Some(s)
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn test_parse_minimal_database() {

        let mut data = Vec::new();
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(b"foo\0bar\0");
        data.extend_from_slice(b"baz.shp\0quux\0");

        let db = XccDatabase::from_bytes(&data).expect("parse should succeed");
        assert_eq!(db.len(), 2);
        assert_eq!(db.entries()[0].filename, "foo");
        assert_eq!(db.entries()[0].description, "bar");
        assert_eq!(db.entries()[1].filename, "baz.shp");
        assert_eq!(db.entries()[1].description, "quux");
    }

    #[test]
    fn test_find_case_insensitive() {
        let mut data = Vec::new();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(b"Game.FNT\0game font\0");

        let db = XccDatabase::from_bytes(&data).expect("parse");
        assert!(db.find("game.fnt").is_some());
        assert!(db.find("GAME.FNT").is_some());
        assert!(db.find("nonexistent").is_none());
    }

    #[test]
    fn test_by_extension() {
        let mut data = Vec::new();
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(b"game.fnt\0font\0");
        data.extend_from_slice(b"rules.ini\0config\0");
        data.extend_from_slice(b"vcr.fnt\0vcr font\0");

        let db = XccDatabase::from_bytes(&data).expect("parse");
        let fonts = db.by_extension("fnt");
        assert_eq!(fonts.len(), 2);
        assert_eq!(fonts[0].filename, "game.fnt");
        assert_eq!(fonts[1].filename, "vcr.fnt");
    }

    #[test]
    fn test_extra_entries_beyond_count() {

        let mut data = Vec::new();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(b"first.shp\0first\0");
        data.extend_from_slice(b"second.shp\0second\0");

        let db = XccDatabase::from_bytes(&data).expect("parse");
        assert_eq!(db.len(), 2);
    }
}
