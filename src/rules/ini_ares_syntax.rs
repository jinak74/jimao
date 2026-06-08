#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::borrow::Cow;
use std::collections::HashMap;

use super::ini_value::truncate_native_bytes;
use super::{
    IniFile, IniSection, NativeLine, find_crc_index_slot, ini_name_crc, lex_line, read_lines,
};

struct LiveSectionIndex {
    pairs: Vec<(i32, usize)>,
    sorted: bool,
    cached: Option<usize>,
    capacity: usize,
}

impl LiveSectionIndex {
    fn new() -> Self {
        Self {
            pairs: Vec::new(),
            sorted: false,
            cached: None,
            capacity: 0,
        }
    }

    fn resume(ini: &mut IniFile) -> Self {
        let pairs = ini.fresh_section_index.take().unwrap_or_else(|| {
            let mut pairs: Vec<_> = ini
                .sections
                .iter()
                .enumerate()
                .map(|(ordinal, section)| (ini_name_crc(&section.name), ordinal))
                .collect();
            crate::util::retail_pointer_sort::sort_by(&mut pairs, |a, b| a.0.cmp(&b.0));
            pairs
        });

        let mut capacity = 0;
        while capacity < pairs.len() {
            capacity += capacity.max(10);
        }
        Self {
            pairs,
            sorted: true,
            cached: None,
            capacity,
        }
    }

    fn find(&mut self, crc: i32) -> Option<usize> {
        if self.pairs.is_empty() {
            return None;
        }
        if let Some(slot) = self.cached
            && self.pairs[slot].0 == crc
        {
            return Some(self.pairs[slot].1);
        }
        if !self.sorted {
            crate::util::retail_pointer_sort::sort_by(&mut self.pairs, |a, b| a.0.cmp(&b.0));
            self.cached = None;
            self.sorted = true;
        }
        let slot = find_crc_index_slot(&self.pairs, crc)?;
        self.cached = Some(slot);
        Some(self.pairs[slot].1)
    }

    fn append(&mut self, crc: i32, ordinal: usize) {
        if self.pairs.len() == self.capacity {
            self.capacity += self.capacity.max(10);
            self.cached = None;
        }
        self.pairs.push((crc, ordinal));
        self.sorted = false;
    }

    fn store(mut self, ini: &mut IniFile) {
        if !self.sorted {
            crate::util::retail_pointer_sort::sort_by(&mut self.pairs, |a, b| a.0.cmp(&b.0));
        }
        ini.fresh_section_index = Some(self.pairs);
    }
}

#[derive(Default)]
struct WrittenSections(HashMap<usize, HashMap<i32, String>>);

fn replace_entry(
    section: &mut IniSection,
    by_crc: &mut HashMap<i32, String>,
    key: &str,
    value: &str,
) {
    if let Some(old) = by_crc.insert(ini_name_crc(key), key.to_owned()) {
        section.entries.remove(&old);
        section.key_order.retain(|stored| *stored != old);
    }
    section.key_order.push(key.to_owned());
    section.entries.insert(key.to_owned(), value.to_owned());
}

fn put_string(
    ini: &mut IniFile,
    index: &mut LiveSectionIndex,
    written: &mut WrittenSections,
    section: &str,
    key: &str,
    value: &str,
) {
    let crc = ini_name_crc(section);
    let at = match index.find(crc) {
        Some(at) => at,
        None => {
            let at = ini.sections.len();
            ini.sections.push(IniSection::new(section.to_owned()));
            index.append(crc, at);
            at
        }
    };
    let body = &mut ini.sections[at];
    let by_crc = written.0.entry(at).or_insert_with(|| {
        body.key_order
            .iter()
            .map(|key| (ini_name_crc(key), key.clone()))
            .collect()
    });
    replace_entry(body, by_crc, key, value);
}

fn is_blank(c: char) -> bool {
    matches!(u32::from(c), 0x01..=0x20 | 0x80..=0xFF)
}

fn pre_process(index: &mut LiveSectionIndex, tail: &str) -> Option<usize> {
    let rest = tail.trim_start_matches(is_blank).strip_prefix(':')?;
    let rest = rest.trim_start_matches(is_blank).strip_prefix('[')?;
    let rest = rest.trim_start_matches(is_blank);
    let end = rest.find([']', ';'])?;
    let name = rest[..end].trim_end_matches(is_blank);
    if !rest[end..].starts_with(']') || name.is_empty() {
        return None;
    }
    let base = index.find(ini_name_crc(name));
    if base.is_none() {
        log::warn!(
            "An INI section inherits from section '{name}', which doesn't exist or has not been parsed yet."
        );
    }
    base
}

#[derive(Debug, Clone, Default)]
pub(super) struct CopyBudget {
    loaded: usize,
    copied: usize,
}

impl CopyBudget {
    fn load(&mut self, bytes: usize) {
        self.loaded = self.loaded.saturating_add(bytes);
    }

    fn charge(&mut self, bytes: usize) -> bool {
        let copied = self.copied.saturating_add(bytes);
        if copied > super::directives::copied_text_budget(self.loaded) {
            return false;
        }
        self.copied = copied;
        true
    }
}

fn copy_section(
    ini: &mut IniFile,
    index: &mut LiveSectionIndex,
    written: &mut WrittenSections,
    base: usize,
    name: &str,
) {
    let bytes = ini.sections[base]
        .physical_entries()
        .map(|(key, value)| key.len() + value.len())
        .sum();
    if !ini.ares_copies.charge(bytes) {

        log::warn!(
            "Section '{name}' does not inherit from '{}': the INI's inherited sections exceed JIM's copy limit.",
            ini.sections[base].name
        );
        return;
    }
    let entries: Vec<(String, String)> = ini.sections[base]
        .physical_entries()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    for (key, value) in &entries {
        put_string(ini, index, written, name, key, value);
    }
}

fn iterator_key<'a>(key: &'a str, counter: &mut i32) -> Cow<'a, str> {
    if key != "+" {
        return Cow::Borrowed(key);
    }
    let key = format!("var_{counter}");
    *counter = counter.wrapping_add(1);
    Cow::Owned(key)
}

pub(super) fn load_fresh(text: &str) -> IniFile {
    let mut ini = IniFile::empty();
    ini.ares_copies.load(text.len());
    let mut index = LiveSectionIndex::new();
    let mut written = WrittenSections::default();

    let mut current: Option<(IniSection, HashMap<i32, String>)> = None;
    for line in read_lines(text) {
        match lex_line(&line) {
            Some(NativeLine::Header { name, tail }) => {
                link(&mut ini, &mut index, current.take());

                if let Some(base) = pre_process(&mut index, tail) {
                    copy_section(&mut ini, &mut index, &mut written, base, name);
                }
                current = Some((IniSection::new(name.to_owned()), HashMap::new()));
            }
            Some(NativeLine::Entry { key, value }) => {
                if let Some((section, by_crc)) = &mut current {

                    let key = iterator_key(key, &mut ini.next_iterator_key);
                    replace_entry(section, by_crc, &key, value);
                }
            }
            None => {}
        }
    }
    link(&mut ini, &mut index, current);
    index.store(&mut ini);
    for section in &mut ini.sections {
        section.build_fresh_index();
    }
    ini.rebuild_first_sections();
    ini
}

fn link(
    ini: &mut IniFile,
    index: &mut LiveSectionIndex,
    section: Option<(IniSection, HashMap<i32, String>)>,
) {
    let Some((section, _)) = section else {
        return;
    };
    if section.entry_count() == 0 {
        return;
    }
    let at = ini.sections.len();
    index.append(ini_name_crc(&section.name), at);
    ini.sections.push(section);
}

pub(super) fn load_into(ini: &mut IniFile, data: &[u8], list: &str) -> IniSection {

    let complete = data
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |end| end + 1);
    let lines = [&data[..complete], &data[complete..]];
    ini.ares_copies.load(data.len());
    let mut index = LiveSectionIndex::resume(ini);
    let mut written = WrittenSections::default();

    let mut section: Option<String> = None;
    let mut first_header = true;
    let mut listed = (IniSection::new(list.to_owned()), HashMap::new());
    'load: for (part, bytes) in lines.into_iter().enumerate() {
        let text = crate::util::native_string::widen_bytes(bytes);
        for line in read_lines(&text) {
            match lex_line(&line) {
                Some(NativeLine::Header { name, tail }) => {
                    let base = if first_header {
                        None
                    } else {

                        pre_process(&mut index, tail)
                    };
                    first_header = false;

                    if part == 1 {
                        break 'load;
                    }

                    if let Some(base) = base {
                        copy_section(ini, &mut index, &mut written, base, name);
                    }
                    section = Some(name.to_owned());
                }
                Some(NativeLine::Entry { key, value }) => {
                    let Some(name) = &section else {
                        continue;
                    };

                    let renamed = iterator_key(key, &mut ini.next_iterator_key);
                    let value = match &renamed {
                        Cow::Owned(renamed) => truncate_native_bytes(value, 0x1FE - renamed.len()),
                        Cow::Borrowed(_) => value,
                    };
                    put_string(ini, &mut index, &mut written, name, &renamed, value);
                    if name.as_str() == list {
                        replace_entry(&mut listed.0, &mut listed.1, &renamed, value);
                    }
                }
                None => {}
            }
        }
    }
    index.store(ini);
    for at in written.0.keys() {
        ini.sections[*at].build_fresh_index();
    }
    ini.rebuild_first_sections();
    listed.0
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "ini_ares_syntax_tests.rs"]
mod tests;
