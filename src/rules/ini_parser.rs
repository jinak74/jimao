#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use crate::rules::error::RulesError;

#[path = "ini_value.rs"]
pub mod ini_value;

#[path = "ini_directives.rs"]
pub mod directives;

#[path = "ini_ares_syntax.rs"]
mod ares_syntax;

use std::borrow::Cow;

use self::ini_value::strtrim_ascii;

const READ_LINE_PAYLOAD: usize = 511;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DigestVerification {
    Empty,
    Missing,
    Valid,
    Invalid,

    Indeterminate,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IniSection {

    pub name: String,

    entries: HashMap<String, String>,

    key_order: Vec<String>,

    projected_values: HashMap<String, Vec<String>>,

    #[serde(skip)]
    duplicate_entries: Vec<(usize, String, String)>,

    #[serde(skip)]
    fresh_index: Option<Vec<(i32, PhysicalEntry)>>,
}

#[derive(Debug, Clone, Copy)]
enum PhysicalEntry {
    First(usize),
    Duplicate(usize),
}

impl PartialEq for IniSection {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.entries == other.entries
            && self.key_order == other.key_order
            && self.projected_values == other.projected_values
            && self.duplicate_entries == other.duplicate_entries
    }
}
impl Eq for IniSection {}

impl<'de> serde::Deserialize<'de> for IniSection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct SavedSection {
            name: String,
            entries: HashMap<String, String>,
            key_order: Vec<String>,
            projected_values: HashMap<String, Vec<String>>,
        }
        let saved = <SavedSection as serde::Deserialize>::deserialize(deserializer)?;
        let ordered: std::collections::HashSet<_> = saved.key_order.iter().collect();
        if ordered.len() != saved.key_order.len()
            || ordered.len() != saved.entries.len()
            || ordered.iter().any(|key| !saved.entries.contains_key(*key))
            || saved
                .projected_values
                .keys()
                .any(|key| !saved.entries.contains_key(key))
        {
            return Err(serde::de::Error::custom("invalid saved INI key order"));
        }
        Ok(Self {
            name: saved.name,
            entries: saved.entries,
            key_order: saved.key_order,
            projected_values: saved.projected_values,
            duplicate_entries: Vec::new(),
            fresh_index: None,
        })
    }
}

impl IniSection {
    pub fn new(name: String) -> Self {
        Self {
            name,
            entries: HashMap::new(),
            key_order: Vec::new(),
            projected_values: HashMap::new(),
            duplicate_entries: Vec::new(),
            fresh_index: None,
        }
    }

    pub(super) fn overlay_rules_pass(&mut self, patch: &IniSection) {
        for key in patch.keys() {
            if let Some(value) = patch.get(key) {
                self.set_projected(key, value);
            }
        }
    }

    fn set_projected(&mut self, key: &str, value: &str) {
        self.fresh_index = None;
        if !self.entries.contains_key(key) {
            self.key_order.push(key.to_string());
        }
        self.entries.insert(key.to_string(), value.to_string());
        self.projected_values
            .entry(key.to_string())
            .or_default()
            .push(value.to_string());
    }

    fn insert_initial(&mut self, key: &str, value: &str) {
        if self.entries.contains_key(key) {
            let index = self.key_order.len() + self.duplicate_entries.len();
            self.duplicate_entries
                .push((index, key.to_string(), value.to_string()));
            return;
        }
        self.key_order.push(key.to_string());
        self.entries.insert(key.to_string(), value.to_string());
    }

    pub fn set(&mut self, key: &str, value: &str) {
        self.fresh_index = None;
        if !self.entries.contains_key(key) {
            self.key_order.push(key.to_string());
        }
        self.entries.insert(key.to_string(), value.to_string());
        self.projected_values.remove(key);
    }

    pub(crate) fn overlay(&mut self, patch: &IniSection) {
        for key in patch.keys() {
            if let Some(value) = patch.entries.get(key) {
                self.set(key, value);
            }
        }
    }

    fn overlay_source(&mut self, patch: &IniSection) {
        for key in patch.keys() {
            let Some(value) = patch.get(key) else {
                continue;
            };
            let Some(index) = self.fresh_index.as_mut() else {
                self.set(key, value);
                continue;
            };
            let crc = ini_name_crc(key);
            match find_crc_index_value(index, crc).copied() {
                Some(PhysicalEntry::First(at)) => {
                    *self
                        .entries
                        .get_mut(&self.key_order[at])
                        .expect("every key_order key has its entry") = value.to_owned();
                }
                Some(PhysicalEntry::Duplicate(at)) => {
                    self.duplicate_entries[at].2 = value.to_owned();
                }
                None => {
                    insert_source_index(index, crc, PhysicalEntry::First(self.key_order.len()));
                    self.insert_initial(key, value);
                }
            }
        }
    }

    fn physical_slots(&self) -> impl Iterator<Item = PhysicalEntry> {
        let mut first = 0..self.key_order.len();
        let mut duplicates = self.duplicate_entries.iter().enumerate().peekable();
        (0..self.key_order.len() + self.duplicate_entries.len()).filter_map(move |index| {
            if duplicates.peek().is_some_and(|(_, (at, ..))| *at == index) {
                duplicates
                    .next()
                    .map(|(at, _)| PhysicalEntry::Duplicate(at))
            } else {
                first.next().map(PhysicalEntry::First)
            }
        })
    }

    fn physical_entry(&self, slot: PhysicalEntry) -> (&str, &str) {
        match slot {
            PhysicalEntry::First(at) => {
                let key = self.key_order[at].as_str();
                (key, self.entries[key].as_str())
            }
            PhysicalEntry::Duplicate(at) => {
                let (_, key, value) = &self.duplicate_entries[at];
                (key, value)
            }
        }
    }

    fn physical_entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.physical_slots().map(|slot| self.physical_entry(slot))
    }

    fn kept_entries(&self, dropped: &[&str]) -> Option<Vec<(&str, &str)>> {
        let mut any = false;
        let kept: Vec<_> = self
            .physical_entries()
            .inspect(|_| any = true)
            .filter(|(key, _)| !dropped.contains(key))
            .collect();
        (!kept.is_empty() || !any).then_some(kept)
    }

    pub fn physical_keys(&self) -> impl Iterator<Item = &str> {
        self.physical_entries().map(|(key, _)| key)
    }

    fn build_fresh_index(&mut self) {
        let mut index: Vec<_> = self
            .physical_slots()
            .map(|slot| (ini_name_crc(self.physical_entry(slot).0), slot))
            .collect();

        crate::util::retail_pointer_sort::sort_by(&mut index, |a, b| a.0.cmp(&b.0));
        self.fresh_index = Some(index);
    }

    pub fn empty() -> &'static IniSection {
        static EMPTY: LazyLock<IniSection> = LazyLock::new(|| IniSection::new(String::new()));
        &EMPTY
    }

    fn get(&self, key: &str) -> Option<&str> {
        if let Some(index) = &self.fresh_index {

            return find_crc_index_value(index, ini_name_crc(key))
                .map(|slot| self.physical_entry(*slot).1);
        }
        self.entries.get(key).map(String::as_str)
    }

    fn value(&self, key: &str) -> Option<&str> {
        let value = self.get(key);
        if value.is_some() {
            crate::rules::ares_switch::note_found(&self.name, key);
        }
        value
    }

    pub(crate) fn raw_value(&self, key: &str) -> Option<&str> {
        self.value(key)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn get_for_test(&self, key: &str) -> Option<&str> {
        self.get(key)
    }

    pub fn is_present(&self, key: &str) -> bool {
        self.value(key).is_some()
    }

    fn projected_values(&self, key: &str) -> Option<&[String]> {
        let values = self.projected_values.get(key).map(Vec::as_slice);
        if values.is_some() {
            crate::rules::ares_switch::note_found(&self.name, key);
        }
        values
    }

    pub fn registry_ids(&self) -> Vec<&str> {
        self.key_order
            .iter()
            .filter_map(|key| self.entries.get(key).map(String::as_str))
            .collect()
    }

    pub fn raw_entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.key_order
            .iter()
            .filter_map(|key| Some((key.as_str(), self.entries.get(key)?.as_str())))
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.key_order.iter().map(String::as_str)
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IniFile {
    sections: Vec<IniSection>,

    #[serde(skip)]
    first_section: HashMap<String, usize>,

    #[serde(skip)]
    fresh_section_index: Option<Vec<(i32, usize)>>,

    #[serde(skip)]
    next_iterator_key: i32,

    #[serde(skip)]
    ares_copies: ares_syntax::CopyBudget,
}

impl<'de> serde::Deserialize<'de> for IniFile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct SavedIni {
            sections: Vec<IniSection>,
        }
        let saved = <SavedIni as serde::Deserialize>::deserialize(deserializer)?;
        let mut first_section = HashMap::new();
        for (index, section) in saved.sections.iter().enumerate() {
            first_section.entry(section.name.clone()).or_insert(index);
        }
        Ok(Self {
            sections: saved.sections,
            first_section,
            fresh_section_index: None,
            next_iterator_key: 0,
            ares_copies: ares_syntax::CopyBudget::default(),
        })
    }
}

impl IniFile {
    pub fn empty() -> Self {
        Self {
            sections: Vec::new(),
            first_section: HashMap::new(),
            fresh_section_index: None,
            next_iterator_key: 0,
            ares_copies: ares_syntax::CopyBudget::default(),
        }
    }

    pub fn from_sections(sections: impl IntoIterator<Item = IniSection>) -> Self {
        let mut ini = Self::empty();
        for section in sections {
            ini.replace_first_section(section);
        }
        ini
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_sections_for_test(sections: impl IntoIterator<Item = IniSection>) -> Self {
        Self::from_sections(sections)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, RulesError> {
        let complete = data
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(&[][..], |end| &data[..=end]);
        let text = crate::util::native_string::widen_bytes(complete);
        Ok(Self::from_str(&text))
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "infallible constructor; FromStr would force a Result on every caller"
    )]
    pub fn from_str(text: &str) -> Self {
        if crate::rules::ares_switch::ares_way() {
            ares_syntax::load_fresh(text)
        } else {
            Self::load_fresh(text)
        }
    }

    fn load_fresh(text: &str) -> Self {
        let mut ini = Self::empty();
        let mut current_section = None;
        for line in read_lines(text) {
            match lex_line(&line) {
                Some(NativeLine::Header { name, .. }) => {
                    let index = ini.sections.len();
                    ini.sections.push(IniSection::new(name.to_string()));
                    ini.first_section.entry(name.to_string()).or_insert(index);
                    current_section = Some(index);
                }
                Some(NativeLine::Entry { key, value }) => {
                    if let Some(index) = current_section {
                        ini.sections[index].insert_initial(key, value);
                    }
                }
                None => {}
            }
        }

        ini.discard_entryless_sections();
        for section in &mut ini.sections {
            section.build_fresh_index();
        }
        let mut index: Vec<_> = ini
            .sections
            .iter()
            .enumerate()
            .map(|(ordinal, section)| (ini_name_crc(&section.name), ordinal))
            .collect();
        crate::util::retail_pointer_sort::sort_by(&mut index, |a, b| a.0.cmp(&b.0));
        ini.fresh_section_index = Some(index);
        ini
    }

    fn merge_load(&mut self, data: &[u8], list: &str) -> IniSection {
        ares_syntax::load_into(self, data, list)
    }

    fn discard_entryless_sections(&mut self) {
        self.fresh_section_index = None;
        self.sections.retain(|section| section.entry_count() != 0);
        self.rebuild_first_sections();
    }

    fn rebuild_first_sections(&mut self) {
        self.first_section.clear();
        for (index, section) in self.sections.iter().enumerate() {
            self.first_section
                .entry(section.name.clone())
                .or_insert(index);
        }
    }

    fn section_position(&self, name: &str) -> Option<usize> {
        if let Some(index) = &self.fresh_section_index {
            find_crc_index_value(index, ini_name_crc(name)).copied()
        } else {
            self.first_section.get(name).copied()
        }
    }

    pub fn section(&self, name: &str) -> Option<&IniSection> {
        self.section_position(name)
            .and_then(|index| self.sections.get(index))
    }

    pub fn section_ignore_ascii_case(&self, name: &str) -> Option<&IniSection> {
        self.section(name)
            .or_else(|| self.first_section_ignore_ascii_case(name))
    }

    pub fn first_section_ignore_ascii_case(&self, name: &str) -> Option<&IniSection> {
        self.sections
            .iter()
            .find(|section| section.name.eq_ignore_ascii_case(name))
    }

    pub fn section_or_empty(&self, name: &str) -> &IniSection {
        self.section(name).unwrap_or(IniSection::empty())
    }

    pub fn section_names(&self) -> Vec<&str> {
        self.sections
            .iter()
            .map(|section| section.name.as_str())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    pub(crate) fn remove_section(&mut self, name: &str) {
        while let Some(position) = self
            .sections
            .iter()
            .position(|section| section.name == name)
        {
            self.remove_section_at(position);
        }
    }

    pub(crate) fn remove_digest_for_checked_load(&mut self) {
        let Some(position) = self.section_position("Digest") else {
            return;
        };
        if self.sections[position].read_packed_text().is_empty() {
            return;
        }

        self.remove_section_at(position);
    }

    pub(crate) fn verify_digest(&self, payload_len: usize) -> DigestVerification {
        if payload_len == 0 {
            return DigestVerification::Empty;
        }
        let Some(position) = self.section_position("Digest") else {
            return DigestVerification::Missing;
        };
        let packed = self.sections[position].read_packed_text();
        if packed.is_empty() {
            return DigestVerification::Missing;
        }

        let decoded = crate::util::base64::base64_decode(&packed);
        let expected = crate::util::sha1::sha1_bytes(&self.save_to_pipe(Some("Digest")));
        match decoded {
            Ok(decoded) if decoded.len() >= expected.len() => {
                if decoded[..expected.len()] == expected[..] {
                    DigestVerification::Valid
                } else {
                    DigestVerification::Invalid
                }
            }

            Ok(_) | Err(_) => DigestVerification::Indeterminate,
        }
    }

    fn remove_section_at(&mut self, position: usize) {
        self.sections.remove(position);
        self.rebuild_first_sections();
        if let Some(index) = &mut self.fresh_section_index {
            index.retain_mut(|(_, ordinal)| {
                if *ordinal == position {
                    return false;
                }
                if *ordinal > position {
                    *ordinal -= 1;
                }
                true
            });
        }
    }

    #[cfg(test)]
    pub fn section_count(&self) -> usize {
        self.sections.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn without_entry_for_test(&self, section: &str, key: &str) -> Self {
        let mut ini = self.clone();
        for body in &mut ini.sections {
            if body.name == section {
                body.fresh_index = None;
                body.entries.remove(key);
                body.key_order.retain(|stored| stored.as_str() != key);
                body.projected_values.remove(key);
            }
        }
        ini.discard_entryless_sections();
        ini
    }

    pub fn merge(&mut self, patch: &IniFile) {
        self.fresh_section_index = None;
        for (patch_index, patch_section) in patch.sections.iter().enumerate() {
            if patch.first_section.get(&patch_section.name) != Some(&patch_index) {
                continue;
            }
            self.overlay_section(patch_section);
        }
    }

    pub(crate) fn merge_source_sections(&mut self, patch: &IniFile, add_sections: bool) {
        for (patch_index, section) in patch.sections.iter().enumerate() {
            if patch.first_section.get(&section.name) != Some(&patch_index) {
                continue;
            }
            let selected = patch
                .section(&section.name)
                .expect("the name is one of patch's own sections");
            if let Some(index) = self.section_position(&section.name) {
                self.sections[index].overlay_source(selected);
            } else if add_sections {
                let at = self.sections.len();
                self.sections.push(selected.clone());
                self.first_section.insert(selected.name.clone(), at);
                if let Some(index) = self.fresh_section_index.as_mut() {
                    insert_source_index(index, ini_name_crc(&selected.name), at);
                }
            }
        }
    }

    pub(super) fn merge_rules_projection(&mut self, patch: &IniFile) {
        self.fresh_section_index = None;
        for (patch_index, physical) in patch.sections.iter().enumerate() {
            if patch.first_section.get(&physical.name) != Some(&patch_index) {
                continue;
            }

            let patch_section = patch
                .section(&physical.name)
                .expect("the name is one of patch's own sections");
            if let Some(index) = self.first_section.get(&physical.name).copied() {
                self.sections[index].overlay_rules_pass(patch_section);
            } else {
                let mut section = IniSection::new(physical.name.clone());
                section.overlay_rules_pass(patch_section);
                let index = self.sections.len();
                self.first_section.insert(section.name.clone(), index);
                self.sections.push(section);
            }
        }
    }

    fn overlay_section(&mut self, patch_section: &IniSection) -> usize {
        if let Some(index) = self.first_section.get(&patch_section.name).copied() {
            self.sections[index].overlay(patch_section);
        } else {
            let index = self.sections.len();
            let mut copied = patch_section.clone();
            copied.fresh_index = None;
            self.sections.push(copied);
            self.first_section.insert(patch_section.name.clone(), index);
        }
        patch_section.entry_count()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn projection_section_mut(&mut self, name: &str) -> &mut IniSection {
        self.fresh_section_index = None;
        let index = if let Some(&index) = self.first_section.get(name) {
            index
        } else {
            let index = self.sections.len();
            self.sections.push(IniSection::new(name.to_string()));
            self.first_section.insert(name.to_string(), index);
            index
        };
        &mut self.sections[index]
    }

    pub(super) fn replace_first_section(&mut self, section: IniSection) {
        self.fresh_section_index = None;
        if let Some(index) = self.first_section.get(&section.name).copied() {
            self.sections[index] = section;
        } else {
            let index = self.sections.len();
            self.first_section.insert(section.name.clone(), index);
            self.sections.push(section);
        }
    }

    pub fn content_hash(&self) -> u64 {
        self.content_hash_with(false)
    }

    pub(crate) fn jol_rules_content_hash(&self) -> u64 {
        self.content_hash_with(true)
    }

    fn content_hash_with(&self, omit_jol_map_presentation: bool) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        for section in &self.sections {
            if omit_jol_map_presentation && Self::jol_preview_section(section) {
                continue;
            }
            section.name.hash(&mut hasher);
            for key in section.keys() {
                if omit_jol_map_presentation && Self::jol_map_presentation_key(&section.name, key) {
                    continue;
                }
                key.hash(&mut hasher);
                if let Some(value) = section.get(key) {
                    value.hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    pub(crate) fn source_order_digest(&self) -> [u8; 32] {
        self.source_order_digest_with(false)
    }

    pub(crate) fn jol_effective_map_digest(&self) -> [u8; 32] {
        self.source_order_digest_with(true)
    }

    fn source_order_digest_with(&self, omit_jol_map_presentation: bool) -> [u8; 32] {
        fn field(digest: &mut crate::util::sha256::Sha256, value: &str) {
            digest.update(&(value.len() as u64).to_be_bytes());
            digest.update(value.as_bytes());
        }

        let mut digest = crate::util::sha256::Sha256::new();
        digest.update(b"JIMAO ordered INI\0");
        for section in &self.sections {
            if omit_jol_map_presentation && Self::jol_preview_section(section) {
                continue;
            }
            digest.update(&[0]);
            field(&mut digest, &section.name);
            for (key, value) in section.physical_entries() {
                if omit_jol_map_presentation && Self::jol_map_presentation_key(&section.name, key) {
                    continue;
                }
                digest.update(&[1]);
                field(&mut digest, key);
                field(&mut digest, value);
            }
        }
        digest.finalize()
    }

    // 알려진 지도 표시 필드만 제외하고 시작점과 그 밖의 키의 순서는 그대로 해시한다.
    fn jol_map_presentation_key(section: &str, key: &str) -> bool {
        match section {
            "Basic" => matches!(key, "Name" | "Author"),
            "Preview" => key == "Size",
            "PreviewPack" => !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()),
            _ => false,
        }
    }

    fn jol_preview_section(section: &IniSection) -> bool {
        matches!(section.name.as_str(), "Preview" | "PreviewPack")
            && section
                .physical_keys()
                .all(|key| Self::jol_map_presentation_key(&section.name, key))
    }

    fn save_to_pipe(&self, skip: Option<&str>) -> Vec<u8> {
        self.save_to_pipe_without(skip, &[])
    }

    fn save_to_pipe_without(&self, skip: Option<&str>, dropped: &[&str]) -> Vec<u8> {
        let skipped = skip.and_then(|name| self.section_position(name));
        let mut bytes = Vec::new();
        for (index, section) in self.sections.iter().enumerate() {
            if Some(index) == skipped {
                continue;
            }
            let Some(entries) = section.kept_entries(dropped) else {
                continue;
            };
            if !bytes.is_empty() {
                bytes.extend_from_slice(b"\r\n");
            }
            bytes.push(b'[');
            bytes.extend(crate::util::native_string::narrow_widened(&section.name));
            bytes.extend_from_slice(b"]\r\n");
            for (key, value) in entries {
                bytes.extend(crate::util::native_string::narrow_widened(key));
                bytes.push(b'=');
                bytes.extend(crate::util::native_string::narrow_widened(value));
                bytes.extend_from_slice(b"\r\n");
            }
        }
        bytes
    }

    pub fn differing_sections(&self, other: &IniFile) -> Vec<String> {
        self.differing_sections_without(other, &[])
    }

    pub fn differing_sections_without(&self, other: &IniFile, dropped: &[&str]) -> Vec<String> {
        use std::collections::BTreeMap;
        fn entries<'a>(
            ini: &'a IniFile,
            dropped: &[&str],
        ) -> BTreeMap<&'a str, Vec<(&'a str, &'a str)>> {
            let mut sections: BTreeMap<&str, Vec<_>> = BTreeMap::new();
            for section in &ini.sections {
                if let Some(kept) = section.kept_entries(dropped) {
                    sections
                        .entry(section.name.as_str())
                        .or_default()
                        .extend(kept);
                }
            }
            sections
        }
        let (mine, theirs) = (entries(self, dropped), entries(other, dropped));
        let mut left = mine.keys().copied().peekable();
        let mut right = theirs.keys().copied().peekable();
        let mut names = Vec::new();
        loop {
            match (left.peek().copied(), right.peek().copied()) {
                (None, None) => break,
                (Some(name), None) => {
                    names.push(name);
                    left.next();
                }
                (None, Some(name)) => {
                    names.push(name);
                    right.next();
                }
                (Some(a), Some(b)) => match a.cmp(b) {
                    std::cmp::Ordering::Less => {
                        names.push(a);
                        left.next();
                    }
                    std::cmp::Ordering::Greater => {
                        names.push(b);
                        right.next();
                    }
                    std::cmp::Ordering::Equal => {
                        names.push(a);
                        left.next();
                        right.next();
                    }
                },
            }
        }
        names
            .into_iter()
            .filter(|name| mine.get(name) != theirs.get(name))
            .map(str::to_owned)
            .collect()
    }

    pub fn native_crc(&self) -> u32 {
        crc_of_pipe(&self.save_to_pipe(None))
    }

    pub fn native_crc_without(&self, dropped: &[&str]) -> u32 {
        crc_of_pipe(&self.save_to_pipe_without(None, dropped))
    }

    pub fn multiplayer_digest(&self) -> String {
        crate::util::sha256::sha256_hex(&self.save_to_pipe(None))
    }

    pub fn multiplayer_digest_without(&self, dropped: &[&str]) -> String {
        crate::util::sha256::sha256_hex(&self.save_to_pipe_without(None, dropped))
    }

    pub fn digest_checked_crc(&self) -> u32 {
        let mut checked = self.clone();
        checked.remove_digest_for_checked_load();
        checked.native_crc()
    }
}

fn ini_name_crc(name: &str) -> i32 {

    let narrowed;
    let bytes = if name.is_ascii() {
        name.as_bytes()
    } else {
        narrowed = crate::util::native_string::narrow_widened(name);
        narrowed.as_slice()
    };

    let name = std::ffi::CStr::from_bytes_until_nul(bytes).map_or(bytes, std::ffi::CStr::to_bytes);
    crate::assets::mix_hash::crc_engine(name) as i32
}

enum NativeLine<'a> {

    Header {
        name: &'a str,
        tail: &'a str,
    },
    Entry {
        key: &'a str,
        value: &'a str,
    },
}

fn read_lines(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    text.split('\n').filter_map(|physical_line| {

        let line = physical_line.strip_suffix('\r').unwrap_or(physical_line);
        let line = if line.contains('\r') {
            Cow::Owned(line.replace('\r', ""))
        } else {
            Cow::Borrowed(line)
        };
        if line.is_empty() {
            return None;
        }

        let chunk_end = if line.len() <= READ_LINE_PAYLOAD {
            line.len()
        } else {
            line.char_indices()
                .nth(READ_LINE_PAYLOAD)
                .map_or(line.len(), |(index, _)| index)
        };

        let visible = line[..chunk_end].find('\0').unwrap_or(chunk_end);
        Some(match line {
            Cow::Borrowed(line) => Cow::Borrowed(&line[..visible]),
            Cow::Owned(mut line) => {
                line.truncate(visible);
                Cow::Owned(line)
            }
        })
    })
}

fn lex_line(raw_line: &str) -> Option<NativeLine<'_>> {
    let line = strtrim_ascii(raw_line);
    if line.is_empty() {
        return None;
    }
    if line.starts_with('[')
        && let Some(end) = line.find(']')
    {
        return Some(NativeLine::Header {
            name: &line[1..end],
            tail: &line[end + 1..],
        });
    }

    let payload = raw_line
        .split_once(';')
        .map_or(raw_line, |(head, _)| strtrim_ascii(head));
    let (key, value) = payload.split_once('=')?;
    let key = strtrim_ascii(key);
    let value = strtrim_ascii(value);
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some(NativeLine::Entry { key, value })
}

fn find_crc_index_value<T>(pairs: &[(i32, T)], crc: i32) -> Option<&T> {
    find_crc_index_slot(pairs, crc).map(|slot| &pairs[slot].1)
}

fn find_crc_index_slot<T>(pairs: &[(i32, T)], crc: i32) -> Option<usize> {
    let mut start = 0;
    let mut remaining = pairs;
    while !remaining.is_empty() {
        let middle = remaining.len() / 2;
        match remaining[middle].0.cmp(&crc) {
            std::cmp::Ordering::Equal => return Some(start + middle),
            std::cmp::Ordering::Greater => remaining = &remaining[..middle],
            std::cmp::Ordering::Less => {
                start += middle + 1;
                remaining = &remaining[middle + 1..];
            }
        }
    }
    None
}

fn insert_source_index<T: Copy>(pairs: &mut Vec<(i32, T)>, crc: i32, value: T) {
    // A sorted index with distinct CRCs already holds the value a binary search would
    // return, so the new key can shift into place. Duplicate CRCs still collapse to
    // the search hit before the new key is inserted ahead of any equal CRC.
    let distinct = pairs.windows(2).all(|pair| pair[0].0 != pair[1].0);
    if distinct {
        let at = pairs.partition_point(|&(existing, _)| existing < crc);
        pairs.insert(at, (crc, value));
        return;
    }
    let mut selected = Vec::with_capacity(pairs.len() + 1);
    for &(existing, _) in pairs.iter() {
        if selected.last().is_none_or(|&(last, _)| last != existing) {
            let value = find_crc_index_value(pairs, existing).expect("existing is a CRC in pairs");
            selected.push((existing, *value));
        }
    }
    let at = selected.partition_point(|&(existing, _)| existing < crc);
    selected.insert(at, (crc, value));
    *pairs = selected;
}

fn crc_of_pipe(bytes: &[u8]) -> u32 {
    crate::assets::mix_hash::crc_engine(&crate::util::sha1::sha1_bytes(bytes))
}

pub(crate) fn is_native_none_type_name(value: &str) -> bool {
    value.eq_ignore_ascii_case("none") || value.eq_ignore_ascii_case("<none>")
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "ini_parser_tests.rs"]
mod tests;
