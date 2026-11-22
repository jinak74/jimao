#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::borrow::Cow;

use crate::assets::error::AssetError;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_string::with_ascii_uppercase;
use crate::util::read_helpers::read_u32_le;

mod ares_labels;
use ares_labels::{native_label_search, sort_labels as ares_sort_labels};

const HEADER_MAGIC: u32 = 0x4353_4620;

const LABEL_MAGIC: u32 = 0x4C42_4C20;

const STRING_MAGIC: u32 = 0x5354_5220;

const STRING_EXTRA_MAGIC: u32 = 0x5354_5257;

const MIN_FILE_SIZE: usize = 24;

#[derive(Debug, Clone)]
pub struct CsfFile {
    pub version: u32,
    pub language: u32,

    entries: CsfEntries,

    overrides: LookupMap<String, CsfText>,
    fallbacks: LookupMap<String, CsfText>,
}

#[derive(Debug, Clone)]
enum CsfEntries {
    Raw(LookupMap<String, Option<CsfText>>),
    Ares(Vec<(String, Option<CsfText>)>),
}

#[derive(Debug, Clone)]
struct CsfText {
    value: String,
    raw: String,
    stored_key: String,
}

impl CsfFile {
    pub fn from_bytes(data: &[u8]) -> Result<Self, AssetError> {
        let (
            Some(magic),
            Some(version),
            Some(label_count),
            Some(string_count),
            Some(stored_language),
        ) = (
            read_u32_le(data, 0),
            read_u32_le(data, 4),
            read_u32_le(data, 8),
            read_u32_le(data, 12),
            read_u32_le(data, 20),
        )
        else {
            return Err(AssetError::ParseError {
                format: "CSF".to_string(),
                detail: format!(
                    "file too small: {} bytes (minimum {})",
                    data.len(),
                    MIN_FILE_SIZE
                ),
            });
        };

        if magic != HEADER_MAGIC {
            return Err(AssetError::ParseError {
                format: "CSF".to_string(),
                detail: format!(
                    "bad header magic: {:#010X} (expected {:#010X})",
                    magic, HEADER_MAGIC
                ),
            });
        }

        if label_count == 0 || string_count == 0 {
            return Err(AssetError::ParseError {
                format: "CSF".to_string(),
                detail: "header label and string counts must both be nonzero".to_string(),
            });
        }

        let language = if version >= 2 { stored_language } else { 0 };

        let possible_entries = (data.len() / 22) as u32;
        let mut entries = LookupMap::with_capacity_and_hasher(
            label_count.min(possible_entries) as usize,
            Default::default(),
        );
        let mut offset: usize = 24;

        while let Ok((key, value, next_offset)) = parse_label_entry(data, offset) {
            entries.insert(key, Some(value));
            offset = next_offset;
        }

        log::info!(
            "CSF: parsed {} entries (version={}, language={})",
            entries.len(),
            version,
            language,
        );

        Ok(Self {
            version,
            language,
            entries: CsfEntries::Raw(entries),
            overrides: LookupMap::default(),
            fallbacks: LookupMap::default(),
        })
    }

    pub fn active_csf_name() -> &'static str {
        if crate::util::ra2_launch::enabled() {
            "ra2.csf"
        } else {
            "ra2md.csf"
        }
    }

    pub fn load_active<'a>(
        ares: bool,
        mut lookup: impl FnMut(&str) -> Option<&'a [u8]>,
    ) -> Result<(Self, Vec<String>), AssetError> {
        let csf_name = Self::active_csf_name();
        let bytes = lookup(csf_name).ok_or_else(|| AssetError::AssetNotFound {
            name: csf_name.to_string(),
        })?;
        let mut table = Self::from_bytes(bytes)?;
        let mut admitted = Vec::new();

        if crate::util::ra2_launch::enabled()
            && let Some(md_bytes) = lookup("ra2md.csf")
            && let Ok(md_table) = Self::from_bytes(md_bytes)
        {
            let mut added = 0usize;
            if let (CsfEntries::Raw(base), CsfEntries::Raw(md)) =
                (&mut table.entries, md_table.entries)
            {
                for (key, value) in md {
                    // Entry keeps one hash for the miss path instead of contains_key+insert.
                    use std::collections::hash_map::Entry;
                    if let Entry::Vacant(slot) = base.entry(key) {
                        slot.insert(value);
                        added += 1;
                    }
                }
            }
            if added > 0 {
                log::info!("RA2 CSF fallback: adopted {added} labels from ra2md.csf");
                admitted.push("ra2md.csf".to_string());
            }
        }
        if !ares {
            return Ok((table, admitted));
        }
        if let CsfEntries::Raw(entries) = table.entries {
            let mut labels: Vec<_> = entries.into_iter().collect();

            ares_sort_labels(&mut labels);
            table.entries = CsfEntries::Ares(labels);
        }
        for (name, ignore_language) in table.ares_candidates() {
            if let Some(bytes) = lookup(&name)
                && table.append_ares(bytes, ignore_language)
            {
                admitted.push(name);
            }
        }
        Ok((table, admitted))
    }

    fn ares_candidates(&self) -> impl Iterator<Item = (String, bool)> + use<> {
        let short = match self.language {
            1 => "uk",
            2 => "ge",
            3 => "fr",
            4 => "sp",
            5 => "it",
            6 => "ja",
            7 => "jb",
            8 => "ko",
            9 => "ch",
            _ => "us",
        };
        [
            ("ares.csf".to_string(), true),
            (format!("ares_{short}.csf"), false),
        ]
        .into_iter()
        .chain((0..100).map(|index| (format!("stringtable{index:02}.csf"), false)))
    }

    fn append_ares(&mut self, data: &[u8], ignore_language: bool) -> bool {
        let (Some(magic), Some(version), Some(language)) = (
            read_u32_le(data, 0),
            read_u32_le(data, 4),
            read_u32_le(data, 20),
        ) else {
            return false;
        };
        if magic != HEADER_MAGIC
            || (version as i32) < 2
            || (!ignore_language && ![self.language, u32::MAX].contains(&language))
        {
            return false;
        }

        let CsfEntries::Ares(labels) = &mut self.entries else {
            unreachable!("supplements belong to the active ordered table")
        };
        let mut offset = MIN_FILE_SIZE;
        'records: while let Ok((key, pairs, start)) = parse_label_header(data, offset) {
            let slot =
                native_label_search(labels, &key.to_ascii_uppercase()).unwrap_or_else(|| {
                    labels.push((key.to_ascii_uppercase(), None));
                    labels.len() - 1
                });

            labels[slot].1 = None;
            let mut position = start;
            for index in 0..pairs {
                let Ok((value, next)) = parse_value(data, position, &key) else {
                    break 'records;
                };
                if index == 0 {
                    labels[slot].1 = Some(value);
                }
                position = next;
            }
            offset = position;
        }
        ares_sort_labels(labels);
        true
    }

    pub fn get<'a>(&'a self, key: &'a str) -> Option<&'a str> {
        self.ares_literal(key)
            .or_else(|| self.lookup_text(key).map(|text| text.value.as_str()))
    }

    fn ares_literal<'k>(&self, key: &'k str) -> Option<&'k str> {
        match self.entries {
            CsfEntries::Ares(_) => key.strip_prefix("NOSTR:").map(ares_dynamic_text),
            CsfEntries::Raw(_) => None,
        }
    }

    pub fn raw_entry(&self, key: &str) -> Option<(&str, &str)> {
        self.lookup_text(key)
            .map(|text| (text.stored_key.as_str(), text.raw.as_str()))
    }

    pub fn set_fallback(&mut self, key: &str, value: &str) {
        self.fallbacks
            .insert(key.to_ascii_uppercase(), localized(key, value));
    }

    pub fn set_override(&mut self, key: &str, value: &str) {
        self.overrides
            .insert(key.to_ascii_uppercase(), localized(key, value));
    }

    pub fn clear_localization(&mut self) {
        self.overrides.clear();
        self.fallbacks.clear();
    }

    fn lookup_text(&self, key: &str) -> Option<&CsfText> {
        with_ascii_uppercase(key, |key| {
            let loaded = match &self.entries {
                CsfEntries::Raw(entries) => entries.get(key).and_then(Option::as_ref),
                CsfEntries::Ares(labels) => {
                    native_label_search(labels, key).and_then(|slot| labels[slot].1.as_ref())
                }
            };
            self.overrides
                .get(key)
                .or(loaded)
                .or_else(|| self.fallbacks.get(key))
        })
    }

    pub fn text<'a>(&'a self, key: &str) -> Cow<'a, str> {
        if let Some(literal) = self.ares_literal(key) {
            return Cow::Owned(literal.to_owned());
        }
        if let Some(text) = self.lookup_text(key) {
            return Cow::Borrowed(text.value.as_str());
        }
        let missing = format!("MISSING:'{key}'");
        Cow::Owned(match self.entries {
            CsfEntries::Ares(_) => ares_dynamic_text(&missing).to_owned(),
            CsfEntries::Raw(_) => missing,
        })
    }

    pub fn len(&self) -> usize {
        match &self.entries {
            CsfEntries::Raw(entries) => entries.len(),
            CsfEntries::Ares(labels) => labels.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn entries(&self) -> Box<dyn Iterator<Item = (&str, &str)> + '_> {
        match &self.entries {
            CsfEntries::Raw(entries) => Box::new(
                entries
                    .iter()
                    .filter_map(|(k, v)| v.as_ref().map(|v| (k.as_str(), v.value.as_str()))),
            ),
            CsfEntries::Ares(labels) => Box::new(
                labels
                    .iter()
                    .filter_map(|(k, v)| v.as_ref().map(|v| (k.as_str(), v.value.as_str()))),
            ),
        }
    }
}

fn localized(key: &str, value: &str) -> CsfText {
    CsfText {
        value: value.to_owned(),
        raw: value.to_owned(),
        stored_key: key.to_ascii_uppercase(),
    }
}

const ARES_DYNAMIC_TEXT_CHARS: usize = 0x66 - 1;

fn ares_dynamic_text(text: &str) -> &str {
    text.char_indices()
        .nth(ARES_DYNAMIC_TEXT_CHARS)
        .map_or(text, |(end, _)| &text[..end])
}

pub fn type_ui_name(ui_name: Option<&str>, csf: Option<&CsfFile>) -> String {
    ui_name.map_or_else(String::new, |key| {
        csf.map_or_else(|| key.to_string(), |csf| csf.text(key).into_owned())
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CsfArg<'a> {
    Str(&'a str),
    Int(i64),
}

pub fn format_csf(fmt: &str, args: &[CsfArg]) -> String {
    let mut out = String::with_capacity(fmt.len() + 16);
    let mut next_arg = 0usize;
    let mut i = 0usize;
    while i < fmt.len() {
        let literal = fmt[i..].chars().next().expect("index sits on a char");
        if literal != '%' {
            out.push(literal);
            i += literal.len_utf8();
            continue;
        }

        let start = i;
        let mut j = i + 1;
        while j < fmt.len() {
            let ch = fmt[j..].chars().next().expect("index sits on a char");
            if ch.is_ascii_alphabetic() || ch == '%' {
                break;
            }
            j += ch.len_utf8();
        }
        while j < fmt.len() {
            let ch = fmt[j..].chars().next().expect("index sits on a char");
            if !matches!(ch, 'h' | 'l' | 'w' | 'L') {
                break;
            }
            j += ch.len_utf8();
        }
        if j >= fmt.len() {
            out.push_str(&fmt[start..]);
            break;
        }
        let conv = fmt[j..].chars().next().expect("conversion char remains");
        let after = j + conv.len_utf8();
        i = after;
        match conv {
            '%' => out.push('%'),
            's' | 'S' => match args.get(next_arg) {
                Some(CsfArg::Str(s)) => {
                    out.push_str(s);
                    next_arg += 1;
                }
                _ => out.push_str(&fmt[start..after]),
            },
            'd' | 'i' | 'u' => match args.get(next_arg) {
                Some(CsfArg::Int(v)) => {
                    push_padded_int(&mut out, &fmt[start + 1..j], *v);
                    next_arg += 1;
                }
                _ => out.push_str(&fmt[start..after]),
            },
            _ => out.push_str(&fmt[start..after]),
        }
    }
    out
}

fn push_padded_int(out: &mut String, flags: &str, value: i64) {
    const MAX_PAD_WIDTH: usize = 64;
    let zero_pad = flags.starts_with('0');
    let width: usize = flags
        .chars()
        .skip(usize::from(zero_pad))
        .take_while(|c| c.is_ascii_digit())
        .fold(0usize, |acc, c| {
            (acc * 10 + (c as usize - '0' as usize)).min(MAX_PAD_WIDTH)
        });
    let digits = value.to_string();
    if digits.len() < width {
        let pad = if zero_pad { '0' } else { ' ' };

        if zero_pad && value < 0 {
            out.push('-');
            for _ in 0..(width - digits.len()) {
                out.push(pad);
            }
            out.push_str(&digits[1..]);
            return;
        }
        for _ in 0..(width - digits.len()) {
            out.push(pad);
        }
    }
    out.push_str(&digits);
}

fn parse_label_entry(data: &[u8], offset: usize) -> Result<(String, CsfText, usize), ()> {
    let (label_name, pair_count, mut pos) = parse_label_header(data, offset)?;
    let mut value = CsfText {
        value: String::new(),
        raw: String::new(),
        stored_key: label_name.clone(),
    };
    for _ in 0..pair_count {
        let (parsed, next) = parse_value(data, pos, &label_name)?;
        if value.value.is_empty() {
            value = parsed;
        }
        pos = next;
    }
    Ok((label_name.to_ascii_uppercase(), value, pos))
}

fn parse_label_header(data: &[u8], offset: usize) -> Result<(String, u32, usize), ()> {
    let header = || {
        let rest = data.get(offset..)?;
        if read_u32_le(rest, 0)? != LABEL_MAGIC {
            return None;
        }
        let pair_count: u32 = read_u32_le(rest, 4)?;
        let name_len = read_u32_le(rest, 8)? as usize;
        let name = rest.get(12..)?.get(..name_len)?;
        let label_name = crate::util::native_string::widen_bytes(name);
        Some((label_name, pair_count, offset + 12 + name_len))
    };
    header().ok_or(())
}

fn parse_value(data: &[u8], pos: usize, stored_key: &str) -> Result<(CsfText, usize), ()> {
    let value = || {
        let rest = data.get(pos..)?;
        let str_magic: u32 = read_u32_le(rest, 0)?;
        let has_extra = str_magic == STRING_EXTRA_MAGIC;
        if str_magic != STRING_MAGIC && str_magic != STRING_EXTRA_MAGIC {
            return None;
        }

        let byte_count = (read_u32_le(rest, 4)? as usize).checked_mul(2)?;
        let text = rest.get(8..)?.get(..byte_count)?;
        let mut next = pos + 8 + byte_count;

        if has_extra {
            let extra_len = read_u32_le(data, next)? as usize;
            next = next.checked_add(4)?.checked_add(extra_len)?;
            if next > data.len() {
                return None;
            }
        }
        Some((decode_csf_string(text, stored_key), next))
    };
    value().ok_or(())
}

fn decode_csf_string(encoded: &[u8], stored_key: &str) -> CsfText {
    // Each stored byte is bitwise-not. Not of a little-endian pair is the not of the unit.
    let pair_count = encoded.len() / 2;
    let mut units = vec![0u16; pair_count];
    let groups = pair_count / 4;
    for (index, chunk) in encoded.chunks_exact(8).take(groups).enumerate() {
        let mut word = [0u8; 8];
        word.copy_from_slice(chunk);
        let raw = (!u64::from_le_bytes(word)).to_le_bytes();
        let base = index * 4;
        units[base] = u16::from_le_bytes([raw[0], raw[1]]);
        units[base + 1] = u16::from_le_bytes([raw[2], raw[3]]);
        units[base + 2] = u16::from_le_bytes([raw[4], raw[5]]);
        units[base + 3] = u16::from_le_bytes([raw[6], raw[7]]);
    }
    for index in groups * 4..pair_count {
        let at = index * 2;
        units[index] = !u16::from_le_bytes([encoded[at], encoded[at + 1]]);
    }
    CsfText {
        value: String::from_utf16_lossy(&normalize_whitespace(&units)),
        raw: String::from_utf16_lossy(&units),
        stored_key: stored_key.to_owned(),
    }
}

fn normalize_whitespace(units: &[u16]) -> Vec<u16> {
    const SPACE: u16 = 0x20;
    const NEWLINE: u16 = 0x0A;
    const TAB: u16 = 0x09;
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    let mut prev: u16 = 0;
    let mut at_line_start = true;
    for &c in units {
        if c == SPACE {
            if prev != SPACE && !at_line_start {
                out.push(c);
                at_line_start = false;
                prev = c;
            }
        } else if c == NEWLINE || c == TAB {
            if prev == SPACE {
                out.pop();
            }
            out.push(c);
            at_line_start = true;
            prev = c;
        } else {
            out.push(c);
            at_line_start = false;
            prev = c;
        }
    }
    if prev == SPACE {
        out.pop();
    }
    out
}

#[cfg(any(test, feature = "test-support"))]
fn encode_csf_string(s: &str) -> Vec<u8> {
    let utf16: Vec<u16> = s.encode_utf16().collect();
    utf16
        .iter()
        .flat_map(|c| c.to_le_bytes())
        .map(|b| !b)
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
fn build_test_csf(label: &str, value: &str) -> Vec<u8> {
    let encoded_value: Vec<u8> = encode_csf_string(value);
    let char_count: u32 = value.encode_utf16().count() as u32;

    let mut data: Vec<u8> = Vec::new();

    data.extend_from_slice(&HEADER_MAGIC.to_le_bytes());
    data.extend_from_slice(&3u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&0xAABB_CCDDu32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());

    data.extend_from_slice(&LABEL_MAGIC.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&(label.len() as u32).to_le_bytes());
    data.extend_from_slice(label.as_bytes());

    data.extend_from_slice(&STRING_MAGIC.to_le_bytes());
    data.extend_from_slice(&char_count.to_le_bytes());
    data.extend_from_slice(&encoded_value);

    data
}

#[cfg_attr(
    not(test),
    expect(
        clippy::unwrap_used,
        reason = "a test fixture: a bad fixture is a bug in the test that built it"
    )
)]
#[cfg(any(test, feature = "test-support"))]
pub fn test_csf(entries: &[(&str, &str)]) -> CsfFile {
    assert!(!entries.is_empty());
    let mut data = build_test_csf(entries[0].0, entries[0].1);
    let count = u32::try_from(entries.len()).unwrap().to_le_bytes();
    data[8..12].copy_from_slice(&count);
    data[12..16].copy_from_slice(&count);
    for &(key, value) in &entries[1..] {
        data.extend_from_slice(&build_test_csf(key, value)[24..]);
    }
    CsfFile::from_bytes(&data).unwrap()
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn a_huge_header_label_count_cannot_steer_the_map_reservation() {
        let mut data = Vec::with_capacity(25);
        data.extend_from_slice(&HEADER_MAGIC.to_le_bytes());
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&u32::MAX.to_le_bytes());
        data.extend_from_slice(&u32::MAX.to_le_bytes());
        data.extend_from_slice(&[0; 8]);
        data.push(0);
        let parsed = CsfFile::from_bytes(&data).expect("parse walks until reads fail");
        match parsed.entries {
            CsfEntries::Raw(entries) => assert!(entries.is_empty()),
            CsfEntries::Ares(entries) => assert!(entries.is_empty()),
        }
    }

    fn supplemental_fixture(
        entries: &[(&str, &str)],
        language: u32,
        version: u32,
        counts: u32,
    ) -> Vec<u8> {
        let mut data = build_test_csf(entries[0].0, entries[0].1);
        for &(key, value) in &entries[1..] {
            data.extend_from_slice(&build_test_csf(key, value)[24..]);
        }
        data[4..8].copy_from_slice(&version.to_le_bytes());
        data[8..12].copy_from_slice(&counts.to_le_bytes());
        data[12..16].copy_from_slice(&counts.to_le_bytes());
        data[20..24].copy_from_slice(&language.to_le_bytes());
        data
    }

    #[test]
    fn active_csf_profile_uses_shared_base_and_optional_supplements() {
        let base = build_test_csf("A", "base");
        let extra = build_test_csf("A", "extra");
        for ares in [false, true] {
            let mut requested = Vec::new();
            let (table, admitted) = CsfFile::load_active(ares, |name| {
                requested.push(name.to_string());
                match name {
                    "ra2md.csf" => Some(base.as_slice()),
                    "stringtable00.csf" => Some(extra.as_slice()),
                    _ => None,
                }
            })
            .unwrap();
            assert_eq!(table.get("a"), Some(if ares { "extra" } else { "base" }));
            assert_eq!(admitted.len(), usize::from(ares));
            assert_eq!(requested.len(), if ares { 103 } else { 1 });
            assert!(
                CsfFile::load_active(ares, |_| None).is_err(),
                "base table is required in both profiles"
            );
        }
    }

    #[test]
    fn ares_nostr_labels_answer_with_their_own_text() {
        let base = build_test_csf("NOSTR:Table", "from the table");
        for ares in [false, true] {
            let (table, _) = CsfFile::load_active(ares, |name| {
                (name == "ra2md.csf").then_some(base.as_slice())
            })
            .unwrap();
            if ares {
                assert_eq!(table.get("NOSTR:Table"), Some("Table"));
                assert_eq!(table.text("NOSTR:My Tank"), "My Tank");
                assert_eq!(table.text("nostr:My Tank"), "MISSING:'nostr:My Tank'");
            } else {
                assert_eq!(table.get("NOSTR:Table"), Some("from the table"));
                assert_eq!(table.text("NOSTR:My Tank"), "MISSING:'NOSTR:My Tank'");
            }
        }
    }

    #[test]
    fn ares_dynamic_texts_keep_101_characters() {
        let base = build_test_csf("A", "a");
        let (table, _) = CsfFile::load_active(true, |name| {
            (name == "ra2md.csf").then_some(base.as_slice())
        })
        .unwrap();
        let long = "x".repeat(150);
        assert_eq!(table.text(&format!("NOSTR:{long}")), long[..101]);
        assert_eq!(table.text(&long), format!("MISSING:'{}", &long[..92]));
    }

    #[test]
    fn format_csf_consumes_specifiers_in_order_and_keeps_literals() {
        assert_eq!(
            format_csf(
                "%s $%d",
                &[CsfArg::Str("Grizzly Battle Tank"), CsfArg::Int(700)]
            ),
            "Grizzly Battle Tank $700"
        );

        assert_eq!(format_csf("$%d", &[CsfArg::Int(700)]), "$700");

        assert_eq!(
            format_csf(
                "Power = %d\nDrain = %d",
                &[CsfArg::Int(150), CsfArg::Int(220)]
            ),
            "Power = 150\nDrain = 220"
        );

        assert_eq!(
            format_csf("%d kr %s", &[CsfArg::Int(700), CsfArg::Str("Grizzly")]),
            "700 kr Grizzly"
        );
    }

    #[test]
    fn format_csf_handles_percent_width_and_size_prefixes() {
        assert_eq!(
            format_csf(
                "Time: %02d:%02d:%02d",
                &[CsfArg::Int(1), CsfArg::Int(5), CsfArg::Int(30)]
            ),
            "Time: 01:05:30"
        );
        assert_eq!(format_csf("100%%", &[]), "100%");

        assert_eq!(format_csf("%hs", &[CsfArg::Str("ok")]), "ok");
        assert_eq!(format_csf("%ls", &[CsfArg::Str("ok")]), "ok");
    }

    #[test]
    fn format_csf_caps_a_hostile_pad_width() {
        let out = format_csf("%0999999999999d", &[CsfArg::Int(5)]);
        assert_eq!(out.len(), 64, "{out}");
        assert!(out.ends_with('5') && out.starts_with("000"), "{out}");
    }

    #[test]
    fn format_csf_leaves_unsatisfied_specifiers_visible() {
        assert_eq!(
            format_csf("%s $%d", &[CsfArg::Str("Grizzly")]),
            "Grizzly $%d"
        );
        assert_eq!(format_csf("%d", &[CsfArg::Str("x")]), "%d");
        assert_eq!(format_csf("abc%", &[]), "abc%");
    }

    #[test]
    fn parse_minimal_csf() {
        let data: Vec<u8> = build_test_csf("NAME:MTNK", "Grizzly Battle Tank");
        let csf: CsfFile = CsfFile::from_bytes(&data).expect("should parse");
        assert_eq!(csf.version, 3);
        assert_eq!(csf.language, 0);
        assert_eq!(csf.len(), 1);
        assert_eq!(csf.get("NAME:MTNK"), Some("Grizzly Battle Tank"));
    }

    #[test]
    fn missing_key_uses_native_visible_marker() {
        let data: Vec<u8> = build_test_csf("NAME:MTNK", "Grizzly Battle Tank");
        let csf: CsfFile = CsfFile::from_bytes(&data).expect("should parse");
        assert_eq!(csf.get("NAME:NONEXISTENT"), None);
        assert_eq!(csf.text("NAME:NONEXISTENT"), "MISSING:'NAME:NONEXISTENT'");
    }

    #[test]
    fn language_is_version_gated_dword_at_header_14() {
        let mut data = build_test_csf("A", "B");
        data[16..20].copy_from_slice(&0x1122_3344u32.to_le_bytes());
        data[20..24].copy_from_slice(&0x5566_7788u32.to_le_bytes());
        let csf = CsfFile::from_bytes(&data).expect("version 3");
        assert_eq!(csf.language, 0x5566_7788);

        data[4..8].copy_from_slice(&1u32.to_le_bytes());
        let csf = CsfFile::from_bytes(&data).expect("version 1");
        assert_eq!(csf.language, 0);
    }

    #[test]
    fn header_requires_nonzero_label_and_string_counts() {
        let mut data = build_test_csf("A", "B");
        data[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert!(CsfFile::from_bytes(&data).is_err());

        let mut data = build_test_csf("A", "B");
        data[12..16].copy_from_slice(&0u32.to_le_bytes());
        assert!(CsfFile::from_bytes(&data).is_err());
    }

    #[test]
    fn record_walk_is_not_bounded_by_header_label_count() {
        let mut data = build_test_csf("A", "First");
        let second = build_test_csf("B", "Second");
        data.extend_from_slice(&second[MIN_FILE_SIZE..]);

        let csf = CsfFile::from_bytes(&data).expect("record walk");
        assert_eq!(csf.get("A"), Some("First"));
        assert_eq!(csf.get("B"), Some("Second"));
    }

    #[test]
    fn alternate_record_magics_are_not_accepted() {
        let mut data = build_test_csf("A", "B");
        data[MIN_FILE_SIZE..MIN_FILE_SIZE + 4].copy_from_slice(&0x204C_424Cu32.to_le_bytes());

        let csf = CsfFile::from_bytes(&data).expect("valid header");
        assert!(csf.is_empty());
    }

    #[test]
    fn reject_bad_magic() {
        let mut data: Vec<u8> = build_test_csf("NAME:MTNK", "Tank");
        data[0] = 0x00;
        assert!(CsfFile::from_bytes(&data).is_err());
    }

    #[test]
    fn load_time_whitespace_normalization_matches_engine() {
        let data: Vec<u8> = build_test_csf("Tip:X", "Click to show \n advanced commands");
        let csf: CsfFile = CsfFile::from_bytes(&data).expect("should parse");
        assert_eq!(csf.get("Tip:X"), Some("Click to show\nadvanced commands"));

        let data: Vec<u8> = build_test_csf("A", "  double  space inside ");
        let csf: CsfFile = CsfFile::from_bytes(&data).expect("should parse");
        assert_eq!(csf.get("A"), Some("double space inside"));

        let data: Vec<u8> = build_test_csf("B", "col \t next");
        let csf: CsfFile = CsfFile::from_bytes(&data).expect("should parse");
        assert_eq!(csf.get("B"), Some("col\tnext"));
    }

    #[test]
    fn wrts_entry_with_extra_value() {
        let encoded_value: Vec<u8> = encode_csf_string("Tank");
        let char_count: u32 = "Tank".encode_utf16().count() as u32;
        let extra: &[u8] = b"some_audio_cue";

        let mut data: Vec<u8> = Vec::new();

        data.extend_from_slice(&HEADER_MAGIC.to_le_bytes());
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        data.extend_from_slice(&LABEL_MAGIC.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        let label: &str = "EVA:TankReady";
        data.extend_from_slice(&(label.len() as u32).to_le_bytes());
        data.extend_from_slice(label.as_bytes());

        data.extend_from_slice(&STRING_EXTRA_MAGIC.to_le_bytes());
        data.extend_from_slice(&char_count.to_le_bytes());
        data.extend_from_slice(&encoded_value);
        data.extend_from_slice(&(extra.len() as u32).to_le_bytes());
        data.extend_from_slice(extra);

        let csf: CsfFile = CsfFile::from_bytes(&data).expect("should parse WRTS");
        assert_eq!(csf.get("EVA:TANKREADY"), Some("Tank"));
    }
}
