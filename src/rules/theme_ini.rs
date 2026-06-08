use std::collections::BTreeSet;
use std::sync::Arc;

use crate::assets::asset_manager::AssetManager;
use crate::assets::opus_file;
use crate::rules::ini_parser::{IniFile, IniSection};

const RA2_THEME_INI_NAME: &str = "theme.ini";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeEntry {

    pub key: String,

    pub sound: String,

    pub name_key: String,

    pub duration_seconds: u32,

    pub scenario: i32,

    pub normal: bool,

    pub repeat: bool,

    pub side_name: Option<String>,

    pub available: bool,
}

#[derive(Debug)]
pub struct ThemeCatalog {
    entries: Vec<ThemeEntry>,

    opus_sounds: Arc<BTreeSet<String>>,
}

impl ThemeCatalog {

    pub fn select(assets: &AssetManager) -> Self {
        let mut opus_sounds = BTreeSet::new();
        let mut entries =
            crate::rules::retail_sources::select_ini(assets, assets.ini_roots().theme())
                .map_or_else(|_| Vec::new(), |selected| catalog_from_ini(&selected.ini));
        scan_catalog_availability(&mut entries, assets, &mut opus_sounds);
        if let Ok(selected) = crate::rules::retail_sources::select_ini(assets, RA2_THEME_INI_NAME) {
            let mut ra2_entries = catalog_from_ini(&selected.ini);
            scan_catalog_availability(&mut ra2_entries, assets, &mut opus_sounds);
            for entry in ra2_entries {
                if entry.normal
                    && entry.available
                    && !entries
                        .iter()
                        .any(|yr| yr.key.eq_ignore_ascii_case(&entry.key))
                {
                    entries.push(entry);
                }
            }
        }
        Self {
            entries,
            opus_sounds: Arc::new(opus_sounds),
        }
    }

    pub fn opus_sounds(&self) -> &Arc<BTreeSet<String>> {
        &self.opus_sounds
    }

    pub fn entries(&self) -> &[ThemeEntry] {
        &self.entries
    }

    pub fn entry(&self, index: i32) -> Option<&ThemeEntry> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.entries.get(index))
    }

    #[expect(clippy::wrong_self_convention, reason = "native ThemeClass::From_Name")]
    pub fn from_name(&self, name: &str) -> i32 {
        if name.is_empty() {
            return -1;
        }
        self.entries
            .iter()
            .position(|entry| entry.key.eq_ignore_ascii_case(name))
            .map_or(-1, |index| index as i32)
    }

    pub fn without_scan(mut self) -> Self {
        for entry in &mut self.entries {
            entry.available = false;
            entry.duration_seconds = 0;
        }
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_entries_for_test(entries: Vec<ThemeEntry>) -> Self {
        Self {
            entries,
            opus_sounds: Arc::default(),
        }
    }
}

fn find_section<'a>(ini: &'a IniFile, name: &str) -> Option<&'a IniSection> {
    ini.section(name).or_else(|| {
        ini.section_names()
            .into_iter()
            .find(|candidate| candidate.eq_ignore_ascii_case(name))
            .and_then(|candidate| ini.section(candidate))
    })
}

fn scan_catalog_availability(
    entries: &mut [ThemeEntry],
    assets: &AssetManager,
    opus_sounds: &mut BTreeSet<String>,
) {
    for entry in entries {

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let opus_file = (!entry.sound.is_empty())
            .then(|| assets.get_shared(&opus_file::override_name(&entry.sound)))
            .flatten();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let opus_found = opus_file.as_deref();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let opus_found = (!entry.sound.is_empty())
            .then(|| assets.get_ref(&opus_file::override_name(&entry.sound)))
            .flatten();
        if let Some(opus) = opus_found {
            entry.available = true;
            entry.duration_seconds = opus_file::duration_seconds(opus).unwrap_or(0);
            opus_sounds.insert(entry.sound.to_ascii_lowercase());
            continue;
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let wav_file = (!entry.sound.is_empty())
            .then(|| assets.get_shared(&format!("{}.wav", entry.sound)))
            .flatten();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let wav = wav_file.as_deref();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let wav = (!entry.sound.is_empty())
            .then(|| assets.get_ref(&format!("{}.wav", entry.sound)))
            .flatten();
        entry.available = wav.is_some();
        entry.duration_seconds = wav
            .and_then(crate::assets::wav_file::WavFile::parse)
            .and_then(|wav| wav.native_duration_seconds())
            .unwrap_or(0);
    }
}

pub fn missing_install_music(assets: &AssetManager) -> Vec<String> {
    let mut missing = Vec::new();
    let theme_ini = assets.ini_roots().theme();
    for name in [theme_ini, RA2_THEME_INI_NAME] {
        let selected = match crate::rules::retail_sources::select_ini(assets, name) {
            Ok(selected) => selected,
            Err(error) => {
                if name == theme_ini {
                    missing.push(format!("{name}: {error}"));
                }
                continue;
            }
        };
        let mut entries = catalog_from_ini(&selected.ini);

        scan_catalog_availability(&mut entries, assets, &mut BTreeSet::new());
        for entry in entries {
            if entry.sound.is_empty() {
                continue;
            }
            let wav = format!("{}.wav", entry.sound);
            if !entry.available {
                let issue = format!("{wav}: music track unavailable");
                if !missing.contains(&issue) {
                    missing.push(issue);
                }
            }
        }
    }
    missing
}

pub fn catalog_from_ini(ini: &IniFile) -> Vec<ThemeEntry> {
    let mut entries: Vec<ThemeEntry> = Vec::new();
    let Some(themes) = ini.section("Themes") else {
        return entries;
    };

    for entry_name in themes.keys() {
        let Some(key) = themes.read_name(entry_name, 0x20) else {
            continue;
        };
        let existing = entries
            .iter()
            .position(|entry| entry.key.eq_ignore_ascii_case(key));
        let index = match existing {
            Some(index) => index,
            None => {
                entries.push(ThemeEntry {
                    key: key.to_string(),
                    sound: String::new(),
                    name_key: String::new(),
                    duration_seconds: 0,
                    scenario: 0,
                    normal: true,
                    repeat: false,
                    side_name: None,
                    available: false,
                });
                entries.len() - 1
            }
        };
        let entry = &mut entries[index];
        let Some(section) = find_section(ini, &entry.key) else {
            continue;
        };

        entry.sound = section
            .read_string("Sound", "", 0x100)
            .trim_start_matches(['$', '#'])
            .to_string();
        entry.scenario = section.read_int("Scenario", entry.scenario);
        entry.normal = section.read_bool("Normal", entry.normal);
        entry.repeat = section.read_bool("Repeat", entry.repeat);
        if let Some(side) = section.read_name("Side", 0x80) {
            entry.side_name = Some(side.to_string());
        }
        if entry.normal {

            entry.name_key = section.read_string("Name", "", 0x400);
        }
    }
    entries
}
