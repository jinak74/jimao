#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::collections::{BTreeSet, HashMap};
use std::fmt::{self, Display, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use crate::util::time::{Duration, Instant};

use icu_locale_core::LanguageIdentifier;
use icu_plurals::{PluralCategory, PluralOperands, PluralRules};

use crate::assets::csf_file::CsfFile;

pub(crate) mod cameo_labels;
mod source_brand;

use cameo_labels::CameoLabel;
use source_brand::{han_line, retired_brand_lines, subtitle_han_line, subtitle_retired_brand_line};

pub(crate) use source_brand::interface_language_tag;

mod shipped {
    include!(concat!(env!("OUT_DIR"), "/shipped_languages.rs"));
}

pub const DEFAULT_LANGUAGE: &str = "en";

pub const PSEUDO_LANGUAGE: &str = "qps-ploc";

const FORMS: [(PluralCategory, &str); 6] = [
    (PluralCategory::Zero, "zero"),
    (PluralCategory::One, "one"),
    (PluralCategory::Two, "two"),
    (PluralCategory::Few, "few"),
    (PluralCategory::Many, "many"),
    (PluralCategory::Other, "other"),
];

fn form_name(category: PluralCategory) -> &'static str {
    FORMS
        .iter()
        .find(|(form, _)| *form == category)
        .map_or("other", |(_, name)| name)
}

pub fn is_right_to_left_letter(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

pub(crate) fn is_cjk_sized(cp: u32) -> bool {
    matches!(
        cp,
        0x1100..=0x11FF
            | 0x2E80..=0x2FDF
            | 0x2FF0..=0x31FF
            | 0x3200..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFFEF
            | 0x20000..=0x3FFFF
    )
}

fn reads_right_to_left<'a>(texts: impl IntoIterator<Item = &'a str>) -> bool {
    let first_letter = |text: &str| {
        let mut in_value = false;
        text.chars().find(|&c| {
            match c {
                '{' => in_value = true,
                '}' => in_value = false,
                _ => {}
            }
            !in_value && c.is_alphabetic()
        })
    };
    let balance: i64 = texts
        .into_iter()
        .filter_map(first_letter)
        .map(|c| if is_right_to_left_letter(c) { 1 } else { -1 })
        .sum();
    balance > 0
}

struct Language {
    tag: String,
    name: String,

    strings: HashMap<String, String>,

    right_to_left: bool,

    subtitles: Option<Arc<[u8]>>,

    cameo_labels: HashMap<String, Arc<CameoLabel>>,
}

impl Language {
    fn from_file(tag: &str, text: &str) -> Self {
        let contents = parse(text);
        let strings: HashMap<String, String> = contents
            .entries
            .into_iter()
            .map(|entry| (entry.key(), entry.text))
            .collect();
        Self {
            tag: tag.to_owned(),
            name: contents.name.unwrap_or_else(|| tag.to_owned()),
            right_to_left: reads_right_to_left(strings.values().map(String::as_str)),
            strings,
            subtitles: None,
            cameo_labels: HashMap::new(),
        }
    }

    fn with_companions(mut self, dirs: &[&Path]) -> Self {
        self.subtitles = companion(&self.tag, "subtitles.txt", dirs, &[]);
        if let Some(file) = companion(&self.tag, "cameos", dirs, shipped::CAMEO_LABELS) {
            match cameo_labels::parse(&file) {
                Some(labels) => self.cameo_labels = labels,
                None => log::warn!("jimao.{}.cameos is damaged; skipped", self.tag),
            }
        }
        self
    }

    fn pseudo(english: &Language) -> Self {
        Self {
            tag: PSEUDO_LANGUAGE.to_owned(),
            name: pseudo("Pseudo"),
            strings: english
                .strings
                .iter()
                .map(|(key, text)| (key.clone(), pseudo(text)))
                .collect(),
            right_to_left: false,
            subtitles: None,
            cameo_labels: HashMap::new(),
        }
    }

    fn is_pseudo(&self) -> bool {
        self.tag == PSEUDO_LANGUAGE
    }

    fn plural(&self, key: &str, count: PluralOperands) -> Option<&str> {
        let tag = if self.is_pseudo() {
            DEFAULT_LANGUAGE
        } else {
            &self.tag
        };
        let category = plural_rules(tag).category_for(count);
        self.plural_form(key, category)
            .or_else(|| self.plural_form(key, PluralCategory::Other))
            .or_else(|| self.strings.get(key).map(String::as_str))
    }

    fn plural_form(&self, key: &str, form: PluralCategory) -> Option<&str> {
        let name = form_name(form);
        let mut buffer = [0u8; 256];
        let Some(total) = key
            .len()
            .checked_add(name.len())
            .and_then(|len| len.checked_add(2))
            .filter(|total| *total <= buffer.len())
        else {
            return self
                .strings
                .get(&format!("{key}[{name}]"))
                .map(String::as_str);
        };
        buffer[..key.len()].copy_from_slice(key.as_bytes());
        buffer[key.len()] = b'[';
        let at = key.len() + 1;
        buffer[at..at + name.len()].copy_from_slice(name.as_bytes());
        buffer[total - 1] = b']';
        match std::str::from_utf8(&buffer[..total]) {
            Ok(formed) => self.strings.get(formed).map(String::as_str),
            Err(_) => self
                .strings
                .get(&format!("{key}[{name}]"))
                .map(String::as_str),
        }
    }
}

fn companion(
    tag: &str,
    suffix: &str,
    dirs: &[&Path],
    shipped: &[(&str, &[u8])],
) -> Option<Arc<[u8]>> {
    let file = format!("jimao.{tag}.{suffix}");
    dirs.iter()
        .find_map(|dir| {
            let path = dir.join(&file);
            let bytes = std::fs::read(&path).ok()?;
            let retired_line = (suffix == "subtitles.txt")
                .then(|| subtitle_retired_brand_line(&bytes))
                .flatten();
            let han = (suffix == "subtitles.txt")
                .then(|| subtitle_han_line(&bytes))
                .flatten();
            (!skip_retired_brand(&path, retired_line) && !skip_han_text(&path, han))
                .then_some(bytes)
        })
        .map(Arc::from)
        .or_else(|| {
            shipped
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(tag))
                .map(|(_, file)| Arc::from(*file))
        })
}

fn plural_rules(tag: &str) -> PluralRules {
    let id = LanguageIdentifier::try_from_str(tag).unwrap_or(LanguageIdentifier::UNKNOWN);
    PluralRules::try_new_cardinal((&id).into())
        .or_else(|_| PluralRules::try_new_cardinal((&LanguageIdentifier::UNKNOWN).into()))
        .expect("compiled plural rules hold the root locale")
}

struct Catalog {
    languages: Vec<Arc<Language>>,
    selected: Arc<Language>,
}

impl Catalog {
    fn new(languages: Vec<Arc<Language>>) -> Self {
        let selected = languages[0].clone();
        Self {
            languages,
            selected,
        }
    }

    fn english(&self) -> &Language {
        &self.languages[0]
    }

    fn find(&self, tag: &str) -> Option<&Arc<Language>> {
        let tag = tag.trim();
        self.languages
            .iter()
            .find(|language| language.tag.eq_ignore_ascii_case(tag))
    }

    fn text(&self, key: &str) -> Option<&str> {
        crate::util::native_string::with_ascii_uppercase(key, |key| catalog_text(self, key))
    }

    fn plural(&self, key: &str, count: PluralOperands) -> Option<&str> {
        crate::util::native_string::with_ascii_uppercase(key, |key| catalog_plural(self, key, count))
    }
}

fn catalog_text<'a>(catalog: &'a Catalog, key: &str) -> Option<&'a str> {
    [&*catalog.selected, catalog.english()]
        .into_iter()
        .find_map(|language| language.strings.get(key))
        .map(String::as_str)
}

fn catalog_plural<'a>(catalog: &'a Catalog, key: &str, count: PluralOperands) -> Option<&'a str> {
    catalog
        .selected
        .plural(key, count)
        .or_else(|| catalog.english().plural(key, count))
}

static CATALOG: LazyLock<RwLock<Catalog>> =
    LazyLock::new(|| RwLock::new(Catalog::new(languages(None))));

static CATALOG_REVISION: AtomicU64 = AtomicU64::new(0);

fn install_catalog(next: Catalog) {
    let mut catalog = CATALOG.write().unwrap_or_else(PoisonError::into_inner);
    *catalog = next;
    CATALOG_REVISION.fetch_add(1, Ordering::Relaxed);
}

static SHOW_STRING_KEYS: AtomicBool = AtomicBool::new(false);

static STRING_KEYS_VALUES: AtomicBool = AtomicBool::new(false);

pub fn show_string_keys() -> bool {
    string_keys_enabled() && !STRING_KEYS_VALUES.load(Ordering::Relaxed)
}

pub fn string_keys_enabled() -> bool {
    SHOW_STRING_KEYS.load(Ordering::Relaxed)
}

pub fn set_show_string_keys(enabled: bool) {
    SHOW_STRING_KEYS.store(enabled, Ordering::Relaxed);
    STRING_KEYS_VALUES.store(true, Ordering::Relaxed);
}

pub fn toggle_string_keys() -> bool {
    if !string_keys_enabled() {
        return false;
    }

    STRING_KEYS_VALUES.fetch_xor(true, Ordering::Relaxed)
}

const LANGUAGE_FILE_POLL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct LanguageFileWatch {
    stamped: Vec<(String, u64, u128)>,
    last_poll: Option<Instant>,
}

impl LanguageFileWatch {
    pub fn poll(&mut self, settings_dir: Option<&Path>) -> bool {
        let now = Instant::now();
        if self
            .last_poll
            .is_some_and(|last| now.saturating_duration_since(last) < LANGUAGE_FILE_POLL)
        {
            return false;
        }
        let first = self.last_poll.is_none();
        self.last_poll = Some(now);
        let source_dir = source_language_dir();
        let stamped = language_file_stamp(settings_dir, source_dir.as_deref());
        if !first && stamped == self.stamped {
            return false;
        }
        self.stamped = stamped;
        reload_languages(settings_dir, source_dir.as_deref());
        true
    }
}

fn source_language_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::current_dir().ok()?.join("src").join("i18n");
    dir.is_dir().then_some(dir)
}

fn language_file_stamp(
    settings_dir: Option<&Path>,
    source_dir: Option<&Path>,
) -> Vec<(String, u64, u128)> {
    let mut files: Vec<(String, u64, u128)> = settings_dir
        .into_iter()
        .chain(source_dir)
        .flat_map(|dir| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let entry = entry.ok()?;
                    interface_language_tag(file_tag(&entry.file_name().into_string().ok()?)?)?;
                    let metadata = entry.metadata().ok()?;
                    let modified = metadata
                        .modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?;
                    Some((
                        entry.path().to_string_lossy().into_owned(),
                        metadata.len(),
                        modified.as_nanos(),
                    ))
                })
        })
        .collect();
    files.sort();
    files
}

fn reload_languages(settings_dir: Option<&Path>, source_dir: Option<&Path>) {
    let selected = catalog().selected.tag.clone();
    let mut next = Catalog::new(languages_with_source(settings_dir, source_dir));
    let kept = next.find(&selected).cloned();
    next.selected = match kept {
        Some(language) => language,
        None => next.languages[0].clone(),
    };
    let tag = next.selected.tag.clone();
    install_catalog(next);
    log::info!("Interface language reloaded: {tag}");
}

fn languages_with_source(
    settings_dir: Option<&Path>,
    source_dir: Option<&Path>,
) -> Vec<Arc<Language>> {
    let mut languages = languages(settings_dir);
    let Some(source_dir) = source_dir else {
        return languages;
    };
    for (tag, path) in settings_files(source_dir) {
        let Some(text) = read_language_file(&path) else {
            continue;
        };
        let language = Arc::new(Language::from_file(&tag, &text).with_companions(&[source_dir]));
        if place_language(&mut languages, language) {
            log::info!("jimao.{tag}.ini in the checkout replaces the loaded one");
        }
    }
    languages
}

fn catalog() -> std::sync::RwLockReadGuard<'static, Catalog> {
    CATALOG.read().unwrap_or_else(PoisonError::into_inner)
}

fn languages(settings_dir: Option<&Path>) -> Vec<Arc<Language>> {
    languages_from(installed_language_dir().as_deref(), settings_dir)
}

pub(crate) fn installed_language_dir() -> Option<PathBuf> {
    crate::util::platform_dir::packaged_resource_dir(
        std::env::current_exe().ok()?.parent()?,
        "languages",
    )
}

fn languages_from(installed_dir: Option<&Path>, settings_dir: Option<&Path>) -> Vec<Arc<Language>> {
    let companion_dirs: Vec<&Path> = settings_dir.into_iter().chain(installed_dir).collect();
    let load = |tag: &str, text: &str| {
        Arc::new(Language::from_file(tag, text).with_companions(&companion_dirs))
    };
    let mut languages: Vec<Arc<Language>> = shipped::FILES
        .iter()
        .map(|(tag, text)| load(tag, text))
        .collect();
    if let Some(dir) = installed_dir {
        for (tag, path) in settings_files(dir) {
            if let Some(text) = read_language_file(&path) {
                place_language(&mut languages, load(&tag, &text));
            }
        }
    }
    if let Some(dir) = settings_dir {
        for (tag, path) in settings_files(dir) {
            let Some(text) = read_language_file(&path) else {
                continue;
            };

            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let report = check(name.as_deref().unwrap_or_default(), &text);
            if !report.complete() {
                log::info!("{report}");
            }
            let language = load(&tag, &text);
            if place_language(&mut languages, language.clone()) {
                log::info!("jimao.{tag}.ini in the settings folder replaces the shipped one");
            } else {
                log::info!(
                    "Language {tag} ({}) from the settings folder",
                    language.name
                );
            }
        }
    }
    languages
}

fn skip_retired_brand(path: &Path, line: Option<usize>) -> bool {
    let Some(line) = line else {
        return false;
    };
    log::warn!(
        "{}:{line} contains retired branding. Correct the language source; skipped",
        path.display()
    );
    true
}

fn skip_han_text(path: &Path, line: Option<usize>) -> bool {
    let Some(line) = line else {
        return false;
    };
    log::warn!(
        "{}:{line} contains Han text in an English or Korean translation; skipped",
        path.display()
    );
    true
}

fn read_language_file(path: &Path) -> Option<String> {
    match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(text)) => {
            let retired_line = retired_brand_lines(&text).next();
            (!skip_retired_brand(path, retired_line) && !skip_han_text(path, han_line(&text)))
                .then_some(text)
        }
        Ok(Err(_)) => {
            log::warn!("{} is not UTF-8 text; skipped", path.display());
            None
        }
        Err(error) => {
            log::warn!("Could not read {}: {error}", path.display());
            None
        }
    }
}

fn place_language(languages: &mut Vec<Arc<Language>>, language: Arc<Language>) -> bool {
    match languages
        .iter()
        .position(|known| known.tag.eq_ignore_ascii_case(&language.tag))
    {
        Some(index) => {
            languages[index] = language;
            true
        }
        None => {
            languages.push(language);
            false
        }
    }
}

fn settings_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let tag = interface_language_tag(file_tag(&name)?)?;
            Some((tag.to_owned(), entry.path()))
        })
        .collect();
    files.sort();
    files
}

fn file_tag(name: &str) -> Option<&str> {
    let (prefix, rest) = name.split_at_checked("jimao.".len())?;
    let (tag, suffix) = rest.split_at_checked(rest.len().checked_sub(".ini".len())?)?;
    (prefix.eq_ignore_ascii_case("jimao.")
        && suffix.eq_ignore_ascii_case(".ini")
        && !tag.is_empty())
    .then_some(tag)
}

pub fn init(settings_dir: Option<&Path>, chosen: Option<&str>) -> String {
    let mut catalog = Catalog::new(languages(settings_dir));
    let preferred: Vec<String> = sys_locale::get_locales().collect();
    let tag = preferred_interface_language(chosen, preferred.iter().map(String::as_str));
    if chosen.is_some_and(|tag| interface_language_tag(tag).is_none()) {
        log::info!("Unsupported saved interface language; using English");
    }
    catalog.selected = catalog.find(tag).unwrap_or(&catalog.languages[0]).clone();
    let tag = catalog.selected.tag.clone();
    log::info!("Interface language: {tag} ({})", catalog.selected.name);
    install_catalog(catalog);
    tag
}

fn preferred_interface_language<'a>(
    chosen: Option<&str>,
    preferred: impl Iterator<Item = &'a str>,
) -> &'static str {
    match chosen {
        Some(tag) => interface_language_tag(tag).unwrap_or(DEFAULT_LANGUAGE),
        None => best_match(&source_brand::INTERFACE_LANGUAGES, preferred)
            .map_or(DEFAULT_LANGUAGE, |index| {
                source_brand::INTERFACE_LANGUAGES[index]
            }),
    }
}

pub fn select(tag: &str) -> bool {
    let Some(tag) = interface_language_tag(tag) else {
        return false;
    };
    let language = {
        let mut catalog = CATALOG.write().unwrap_or_else(PoisonError::into_inner);
        let Some(language) = catalog.find(tag).cloned() else {
            return false;
        };
        catalog.selected = language.clone();
        CATALOG_REVISION.fetch_add(1, Ordering::Relaxed);
        language
    };

    log::info!("Interface language: {} ({})", language.tag, language.name);
    true
}

pub fn selected_language() -> String {
    catalog().selected.tag.clone()
}

pub fn subtitle_file() -> Option<Arc<[u8]>> {
    catalog().selected.subtitles.clone()
}

pub fn cameo_label(file: &str) -> Option<Arc<CameoLabel>> {
    catalog()
        .selected
        .cameo_labels
        .get(&file.to_ascii_lowercase())
        .cloned()
}

pub fn catalog_revision() -> u64 {
    CATALOG_REVISION.load(Ordering::Relaxed)
}

pub fn interface_language() -> (u64, String, bool) {
    let catalog = catalog();
    (
        CATALOG_REVISION.load(Ordering::Relaxed),
        catalog.selected.tag.clone(),
        catalog.selected.right_to_left,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageChoice {
    pub tag: String,

    pub name: String,
}

#[cfg(test)]
pub(crate) fn shipped_texts(wanted: impl Fn(&str) -> bool) -> Vec<(String, String, String)> {
    let languages: Vec<Language> = shipped::FILES
        .iter()
        .map(|(tag, text)| Language::from_file(tag, text))
        .collect();
    let pseudo = Language::pseudo(&languages[0]);
    languages
        .iter()
        .chain([&pseudo])
        .flat_map(|language| {
            language
                .strings
                .iter()
                .filter(|(label, _)| wanted(label))
                .map(|(label, text)| (language.tag.clone(), label.clone(), text.clone()))
        })
        .collect()
}

pub fn choices() -> Vec<LanguageChoice> {
    let catalog = catalog();
    catalog
        .languages
        .iter()
        .map(|language| LanguageChoice {
            tag: language.tag.clone(),
            name: language.name.clone(),
        })
        .collect()
}

pub(crate) fn best_match<'a>(
    available: &[&str],
    preferred: impl Iterator<Item = &'a str>,
) -> Option<usize> {
    let available: Vec<Option<Subtags>> = available.iter().map(|tag| Subtags::of(tag)).collect();
    preferred.filter_map(Subtags::of).find_map(|wanted| {
        available
            .iter()
            .enumerate()
            .filter_map(|(index, have)| Some((index, have.as_ref()?.closeness(&wanted)?)))
            .max_by_key(|&(index, closeness)| (closeness, std::cmp::Reverse(index)))
            .map(|(index, _)| index)
    })
}

struct Subtags {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Subtags {
    fn of(tag: &str) -> Option<Self> {
        let tag = tag.split(['.', '@']).next()?.replace('_', "-");
        let id = LanguageIdentifier::try_from_str(&tag).ok()?;
        let language = id.language.as_str().to_owned();
        let region = id.region.map(|region| region.as_str().to_owned());
        let script = id
            .script
            .map(|script| script.as_str().to_owned())
            .or_else(|| {
                (language == "zh").then(|| {
                    match region.as_deref() {
                        Some("TW" | "HK" | "MO") => "Hant",
                        _ => "Hans",
                    }
                    .to_owned()
                })
            });
        (language != "und").then_some(Self {
            language,
            script,
            region,
        })
    }

    fn closeness(&self, wanted: &Subtags) -> Option<u8> {
        (self.language == wanted.language).then(|| {
            let script =
                self.script.is_none() || wanted.script.is_none() || self.script == wanted.script;
            u8::from(script) * 2 + u8::from(self.region.is_some() && self.region == wanted.region)
        })
    }
}

pub fn apply(csf: &mut CsfFile) {
    apply_catalog(&catalog(), csf, show_string_keys());
}

fn apply_catalog(catalog: &Catalog, csf: &mut CsfFile, show_keys: bool) {
    csf.clear_localization();
    let single = |(key, _): &(&String, &String)| !key.ends_with(']');
    for (key, text) in catalog.english().strings.iter().filter(single) {
        if csf.get(key).is_some_and(|value| han_line(value).is_some()) {
            csf.set_override(key, text);
        } else {
            csf.set_fallback(key, text);
        }
    }
    if catalog.selected.is_pseudo() {
        let game: Vec<(String, String)> = csf
            .entries()
            .map(|(key, text)| (key.to_owned(), pseudo(text)))
            .collect();
        for (key, text) in game {
            csf.set_override(&key, &text);
        }
    }
    for (key, text) in catalog.selected.strings.iter().filter(single) {
        csf.set_override(key, text);
    }
    if show_keys {
        let catalog_keys = catalog
            .english()
            .strings
            .keys()
            .chain(catalog.selected.strings.keys())
            .filter(|key| !key.ends_with(']'));
        let keys: Vec<String> = csf
            .entries()
            .map(|(key, _)| key)
            .chain(catalog_keys.map(String::as_str))
            .map(str::to_ascii_uppercase)
            .collect();
        for key in keys {
            csf.set_override(&key, &key);
        }
    }
}

pub fn label(csf: Option<&CsfFile>, key: &str, fallback: &str) -> String {
    if show_string_keys() {
        return key.to_ascii_uppercase();
    }
    if key.starts_with("JIM:") {
        return tr(key);
    }
    csf.map_or_else(|| fallback.to_owned(), |csf| csf.text(key).into_owned())
}

pub fn tr(key: &str) -> String {
    if show_string_keys() {
        return key.to_ascii_uppercase();
    }
    catalog()
        .text(key)
        .map_or_else(|| missing(key), str::to_owned)
}

pub fn tr_fill(key: &str, values: &[(&str, &dyn Display)]) -> String {
    fill(&tr(key), values)
}

pub fn tr_count<N>(key: &str, count: N, values: &[(&str, &dyn Display)]) -> String
where
    N: Into<PluralOperands> + Display + Copy,
{
    if show_string_keys() {
        return key.to_ascii_uppercase();
    }
    let text = catalog()
        .plural(key, count.into())
        .map_or_else(|| missing(key), str::to_owned);
    let mut all: Vec<(&str, &dyn Display)> = vec![("count", &count)];
    all.extend_from_slice(values);
    fill(&text, &all)
}

pub fn find(key: &str) -> Option<String> {
    catalog().text(key).map(str::to_owned)
}

pub fn find_count(key: &str, count: PluralOperands) -> Option<String> {
    catalog().plural(key, count).map(str::to_owned)
}

fn missing(key: &str) -> String {
    format!("MISSING:'{key}'")
}

pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    filled(text, values).0
}

pub fn fill_all(text: &str, values: &[(&str, &dyn Display)]) -> Option<String> {
    let (out, complete) = filled(text, values);
    complete.then_some(out)
}

fn filled(text: &str, values: &[(&str, &dyn Display)]) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut complete = true;
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name = after.find('}').map(|close| (close, &after[..close]));
        let value = name.and_then(|(close, name)| {
            let value = values.iter().find(|(key, _)| *key == name)?.1;
            Some((close, value))
        });
        match value {
            Some((close, value)) => {
                let _ = write!(out, "{value}");
                rest = &after[close + 1..];
            }
            None => {
                complete &= name.is_none();
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, complete)
}

pub fn pseudo(text: &str) -> String {
    if text.trim().is_empty() {
        return text.to_owned();
    }
    const LOWER: [char; 26] = [
        'å', 'ƀ', 'ç', 'ð', 'é', 'ƒ', 'ĝ', 'ĥ', 'î', 'ĵ', 'ķ', 'ļ', 'ɱ', 'ñ', 'ö', 'þ', 'ǫ', 'ŕ',
        'š', 'ţ', 'û', 'ṽ', 'ŵ', 'ẋ', 'ý', 'ž',
    ];
    const UPPER: [char; 26] = [
        'Å', 'Ɓ', 'Ç', 'Ð', 'É', 'Ƒ', 'Ĝ', 'Ĥ', 'Î', 'Ĵ', 'Ķ', 'Ļ', 'Ṁ', 'Ñ', 'Ö', 'Þ', 'Ǫ', 'Ŕ',
        'Š', 'Ţ', 'Û', 'Ṽ', 'Ŵ', 'Ẋ', 'Ý', 'Ž',
    ];
    let mut out = String::with_capacity(text.len() * 2 + 2);
    out.push('[');
    let mut letters = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                out.push(c);
                for c in chars.by_ref() {
                    out.push(c);
                    if c == '}' {
                        break;
                    }
                }
            }
            '%' => {
                out.push(c);
                while let Some(&c) = chars.peek() {
                    out.push(c);
                    chars.next();
                    if !(c.is_ascii_digit() || "-+ #.lhz$".contains(c)) {
                        break;
                    }
                }
            }
            'a'..='z' => {
                out.push(LOWER[(c as u8 - b'a') as usize]);
                letters += 1;
            }
            'A'..='Z' => {
                out.push(UPPER[(c as u8 - b'A') as usize]);
                letters += 1;
            }
            _ => out.push(c),
        }
    }

    let extra = if letters <= 1 {
        0
    } else if letters <= 10 {
        letters.div_ceil(2)
    } else {
        letters.div_ceil(3)
    };
    if extra > 0 {
        out.push(' ');
        for index in 0..extra {
            out.push(if index % 6 == 5 { ' ' } else { '~' });
        }
    }
    out.push(']');
    out
}

struct FileContents {
    name: Option<String>,
    entries: Vec<Entry>,
    problems: Vec<String>,
}

struct Entry {
    line: usize,
    label: String,
    form: Option<PluralCategory>,
    text: String,
}

impl Entry {
    fn key(&self) -> String {
        let mut key = self.label.to_ascii_uppercase();
        if let Some(form) = self.form {
            let _ = write!(key, "[{}]", form_name(form));
        }
        key
    }
}

fn parse(text: &str) -> FileContents {
    #[derive(PartialEq)]
    enum Section {
        None,
        Language,
        Strings,
        Unknown,
    }
    let mut contents = FileContents {
        name: None,
        entries: Vec::new(),
        problems: Vec::new(),
    };
    let mut section = Section::None;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = match name.trim() {
                name if name.eq_ignore_ascii_case("Language") => Section::Language,
                name if name.eq_ignore_ascii_case("Strings") => Section::Strings,
                name => {
                    contents
                        .problems
                        .push(format!("line {number}: unknown section [{name}]"));
                    Section::Unknown
                }
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            contents
                .problems
                .push(format!("line {number}: not Label=Text: {line}"));
            continue;
        };
        let (key, text) = (key.trim(), value.trim().replace("\\n", "\n"));
        match section {
            Section::Language if key.eq_ignore_ascii_case("Name") => contents.name = Some(text),
            Section::Language => contents.problems.push(format!(
                "line {number}: [Language] has only Name=, not {key}="
            )),
            Section::Strings => {
                let (label, form) = match key.strip_suffix(']').and_then(|key| key.split_once('['))
                {
                    Some((label, form)) => {
                        let Some(&(category, _)) = FORMS
                            .iter()
                            .find(|(_, name)| name.eq_ignore_ascii_case(form.trim()))
                        else {
                            contents.problems.push(format!(
                                "line {number}: [{form}] is not a plural form; use zero, one, two, few, many or other"
                            ));
                            continue;
                        };
                        (label.trim(), Some(category))
                    }
                    None => (key, None),
                };
                if label.is_empty() {
                    contents
                        .problems
                        .push(format!("line {number}: a text without a label"));
                    continue;
                }
                contents.entries.push(Entry {
                    line: number,
                    label: label.to_owned(),
                    form,
                    text,
                });
            }
            Section::None => contents
                .problems
                .push(format!("line {number}: a text before [Strings]")),
            Section::Unknown => {}
        }
    }
    contents
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name))
        .filter(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .collect()
}

pub struct CheckReport {
    file: String,
    tag: Option<String>,
    name: Option<String>,
    forms: Vec<&'static str>,
    right_to_left: bool,
    labels: usize,
    untranslated: Vec<(String, String)>,
    missing_forms: Vec<String>,
    placeholders: Vec<String>,
    unknown: Vec<String>,
    game_labels: usize,
    problems: Vec<String>,
}

impl CheckReport {
    pub fn complete(&self) -> bool {
        self.tag.is_some()
            && self.untranslated.is_empty()
            && self.missing_forms.is_empty()
            && self.placeholders.is_empty()
            && self.unknown.is_empty()
            && self.problems.is_empty()
    }
}

impl Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(tag) = &self.tag else {
            return writeln!(
                f,
                "{}: name a language file jimao.<tag>.ini, with a language tag such as de, pt-BR or zh-CN",
                self.file
            );
        };
        writeln!(
            f,
            "{}: {} ({tag}), plural forms {}{}",
            self.file,
            self.name.as_deref().unwrap_or("no [Language] Name="),
            self.forms.join(", "),
            if self.right_to_left {
                ", reads right to left"
            } else {
                ""
            }
        )?;
        let translated = self.labels - self.untranslated.len();
        writeln!(f, "{translated} of {} JIM texts translated", self.labels)?;
        if self.game_labels > 0 {
            writeln!(f, "{} of the game's own texts translated", self.game_labels)?;
        }
        let mut list = |heading: &str, lines: &mut dyn Iterator<Item = String>| -> fmt::Result {
            let lines: Vec<String> = lines.collect();
            if !lines.is_empty() {
                writeln!(f, "\n{heading} ({}):", lines.len())?;
                for line in lines {
                    writeln!(f, "  {line}")?;
                }
            }
            Ok(())
        };
        list(
            "Untranslated, with the English",
            &mut self
                .untranslated
                .iter()
                .map(|(label, english)| format!("{label}={}", english.replace('\n', "\\n"))),
        )?;
        list(
            "Plural forms missing",
            &mut self.missing_forms.iter().cloned(),
        )?;
        list(
            "Values that differ from the English",
            &mut self.placeholders.iter().cloned(),
        )?;
        list(
            "JIM labels English does not have (misspelt, or no longer used)",
            &mut self.unknown.iter().cloned(),
        )?;
        list("Lines not understood", &mut self.problems.iter().cloned())?;
        if self.complete() {
            writeln!(f, "\nComplete.")?;
        }
        Ok(())
    }
}

pub fn check(file_name: &str, text: &str) -> CheckReport {
    let english = parse(shipped::FILES[0].1);
    let tag = file_tag(file_name)
        .filter(|tag| LanguageIdentifier::try_from_str(tag).is_ok())
        .map(str::to_owned);
    let contents = parse(text);
    let rules = plural_rules(tag.as_deref().unwrap_or(DEFAULT_LANGUAGE));
    let forms: Vec<PluralCategory> = rules.categories().collect();
    let mut report = CheckReport {
        file: file_name.to_owned(),
        tag,
        name: contents.name.clone(),
        forms: forms.iter().map(|&form| form_name(form)).collect(),
        right_to_left: reads_right_to_left(
            contents.entries.iter().map(|entry| entry.text.as_str()),
        ),
        labels: 0,
        untranslated: Vec::new(),
        missing_forms: Vec::new(),
        placeholders: Vec::new(),
        unknown: Vec::new(),
        game_labels: 0,
        problems: contents.problems,
    };
    report.problems.extend(
        retired_brand_lines(text).map(|line| {
            format!("line {line}: correct the retired branding in the language source")
        }),
    );

    let mut english_labels: Vec<(String, String, Vec<&Entry>)> = Vec::new();
    for entry in &english.entries {
        let upper = entry.label.to_ascii_uppercase();
        match english_labels
            .iter_mut()
            .find(|(label, _, _)| label.to_ascii_uppercase() == upper)
        {
            Some((_, _, entries)) => entries.push(entry),
            None => english_labels.push((entry.label.clone(), upper, vec![entry])),
        }
    }
    let mut translated: HashMap<String, Vec<&Entry>> = HashMap::new();
    for entry in &contents.entries {
        translated
            .entry(entry.label.to_ascii_uppercase())
            .or_default()
            .push(entry);
    }
    report.labels = english_labels.len();
    for (label, upper, english_entries) in &english_labels {
        let Some(entries) = translated.get(upper) else {
            let english_text = english_entries
                .iter()
                .find(|entry| entry.form.is_none_or(|form| form == PluralCategory::Other))
                .map_or(String::new(), |entry| entry.text.clone());
            report.untranslated.push((label.clone(), english_text));
            continue;
        };
        let plural = english_entries.iter().any(|entry| entry.form.is_some());
        if plural {
            let plain = entries.iter().any(|entry| entry.form.is_none());
            for &form in &forms {
                let given = entries.iter().any(|entry| entry.form == Some(form));
                if !given && !(plain && forms == [PluralCategory::Other]) {
                    report
                        .missing_forms
                        .push(format!("{label}[{}]", form_name(form)));
                }
            }
        }
        let wanted: BTreeSet<&str> = english_entries
            .iter()
            .flat_map(|entry| placeholders(&entry.text))
            .filter(|name| !plural || *name != "count")
            .collect();
        for entry in entries {
            let have = placeholders(&entry.text);
            let lacking: Vec<&str> = wanted.difference(&have).copied().collect();
            let extra: Vec<&str> = have
                .iter()
                .copied()
                .filter(|name| !wanted.contains(name) && !(plural && *name == "count"))
                .collect();
            if !lacking.is_empty() || !extra.is_empty() {
                let mut line = format!("line {}: {}", entry.line, entry.key());
                for name in lacking {
                    let _ = write!(line, ", needs {{{name}}}");
                }
                for name in extra {
                    let _ = write!(line, ", English has no {{{name}}}");
                }
                report.placeholders.push(line);
            }
        }
    }
    for (upper, entries) in &translated {
        let known = english_labels.iter().any(|(_, label, _)| label == upper);
        if known {
            continue;
        }
        if upper.starts_with("JIM:") {
            report
                .unknown
                .push(format!("line {}: {}", entries[0].line, entries[0].label));
        } else {
            report.game_labels += 1;
        }
    }
    report.unknown.sort();
    report
}

#[cfg(all(test, tests_root))]
mod tests {
    use super::*;
    use crate::assets::csf_file::test_csf;

    fn language(tag: &str, text: &str) -> Arc<Language> {
        Arc::new(Language::from_file(tag, text))
    }

    fn catalog_with(selected: &str, file: &str) -> Catalog {
        let english = language("en", shipped::FILES[0].1);
        let mut catalog = Catalog::new(vec![english, language(selected, file)]);
        catalog.selected = catalog.languages[1].clone();
        catalog
    }

    #[test]
    fn autoload_result_line_ships_with_a_count_slot() {
        let english = language("en", shipped::FILES[0].1);
        let template = english
            .strings
            .get("JIM:EVAAUTOLOADED")
            .map(String::as_str)
            .expect("the AutoLoad result line is in the English file");
        let filled = fill(template, &[("count", &3usize)]);
        assert!(filled.contains('3'));
        assert!(!filled.contains("{count}"));
    }

    #[test]
    fn text_only_eva_alert_lines_ship_without_a_name_slot() {
        let english = language("en", shipped::FILES[0].1);
        for key in [
            "JIM:EVABASEUNDERATTACK",
            "JIM:EVAHARVESTERUNDERATTACK",
            "JIM:EVAALLYUNDERATTACK",
            "JIM:EVACASHSTOLEN",
            "JIM:EVANEWCONSTRUCTION",
        ] {
            let text = english
                .strings
                .get(key)
                .map(String::as_str)
                .unwrap_or_else(|| panic!("{key} is missing from the English file"));
            assert!(!text.is_empty(), "{key} is empty");
            assert!(!text.contains("{name}"), "{key} must not need a subject");
        }
    }

    #[test]
    fn info_status_lines_ship_with_their_slots() {
        let english = language("en", shipped::FILES[0].1);
        for (key, slot) in [
            ("JIM:INFORELOAD", "{time}"),
            ("JIM:INFOBUILDINGREPAIR", "{time}"),
            ("JIM:INFOBUILDINGREPAIR", "{cost}"),
        ] {
            let text = english
                .strings
                .get(key)
                .map(String::as_str)
                .unwrap_or_else(|| panic!("{key} is missing from the English file"));
            assert!(text.contains(slot), "{key} must contain {slot}");
        }
    }

    #[test]
    fn a_languages_companion_files_load_from_beside_its_text() {
        let dir = std::env::temp_dir().join(format!("jim-i18n-beside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("jimao.ko.ini"), "[Language]\nName=Test\n").unwrap();
        std::fs::write(dir.join("jimao.en.ini"), "[Language]\nName=Other\n").unwrap();
        std::fs::write(dir.join("jimao.ko.subtitles.txt"), b"cues").unwrap();
        let canvas = vec![1u8; cameo_labels::CAMEO_WIDTH * cameo_labels::CAMEO_HEIGHT];
        let labels = cameo_labels::test_support::label_file("icon.shp", 40, &canvas, &canvas);
        std::fs::write(dir.join("jimao.ko.cameos"), labels).unwrap();
        std::fs::write(dir.join("jimao.en.cameos"), b"damaged").unwrap();

        let loaded = languages(Some(&dir));
        let find = |tag: &str| loaded.iter().find(|language| language.tag == tag).unwrap();
        assert_eq!(find("ko").subtitles.as_deref(), Some(&b"cues"[..]));
        assert!(find("ko").cameo_labels.contains_key("icon.shp"));
        assert_eq!(find("en").subtitles, None);
        assert!(find("en").cameo_labels.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_installed_language_can_be_replaced_and_removed() {
        let root = std::env::temp_dir().join(format!("jim-i18n-installed-{}", std::process::id()));
        let installed = root.join("languages");
        let settings = root.join("settings");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::create_dir_all(&settings).unwrap();
        let installed_text = installed.join("jimao.ko.ini");
        let settings_text = settings.join("jimao.ko.ini");
        std::fs::write(&installed_text, "[Language]\nName=Installed\n").unwrap();
        std::fs::write(installed.join("jimao.ko.subtitles.txt"), b"cues").unwrap();
        let load = || {
            languages_from(Some(&installed), Some(&settings))
                .into_iter()
                .find(|language| language.tag == "ko")
        };

        let language = load().expect("the installed language");
        assert_eq!(language.name, "Installed");
        assert_eq!(language.subtitles.as_deref(), Some(&b"cues"[..]));

        std::fs::write(&settings_text, "[Language]\nName=Mine\n").unwrap();
        let language = load().expect("the player's copy");
        assert_eq!(language.name, "Mine");
        assert_eq!(language.subtitles.as_deref(), Some(&b"cues"[..]));

        std::fs::remove_file(&settings_text).unwrap();
        std::fs::remove_file(&installed_text).unwrap();
        assert_eq!(load().unwrap().name, "조선어");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn each_installers_language_folder_is_found() {
        let root = std::env::temp_dir().join(format!("jim-i18n-layouts-{}", std::process::id()));
        for (program, folder) in [
            ("windows", "windows/languages"),
            (
                "JIMAO.app/Contents/MacOS",
                "JIMAO.app/Contents/Resources/languages",
            ),
            ("AppDir/usr/bin", "AppDir/usr/share/jimao/languages"),
            ("Launcher/usr/bin", "Launcher/usr/lib/JIMAO/languages"),
        ] {
            let program = root.join(program);
            let folder = root.join(folder);
            std::fs::create_dir_all(&program).unwrap();
            assert_eq!(
                crate::util::platform_dir::packaged_resource_dir(&program, "languages"),
                None
            );
            std::fs::create_dir_all(&folder).unwrap();
            let found = crate::util::platform_dir::packaged_resource_dir(&program, "languages")
                .expect("the folder");
            assert_eq!(
                found.canonicalize().unwrap(),
                folder.canonicalize().unwrap()
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn fill_puts_each_value_in_once() {
        let values: [(&str, &dyn Display); 2] = [("name", &"{count}"), ("count", &3)];
        assert_eq!(
            fill("{name} has {count} {rest}", &values),
            "{count} has 3 {rest}"
        );
        assert_eq!(fill_all("{name} has {count} {rest}", &values), None);
        assert_eq!(
            fill_all("{name} has {count} {", &values).as_deref(),
            Some("{count} has 3 {")
        );
    }

    #[test]
    fn the_chosen_language_translates_the_game_and_english_fills_gaps() {
        let file = "[Strings]\nGUI:Ok=확인\nJIM:Pausing=일시 중지 중...\n";
        let catalog = catalog_with("zh-CN", file);
        let mut csf = test_csf(&[("GUI:Ok", "OK"), ("GUI:Cancel", "Cancel")]);
        apply_catalog(&catalog, &mut csf, false);

        assert_eq!(csf.text("GUI:Ok"), "확인");
        assert_eq!(csf.text("GUI:Cancel"), "Cancel");
        assert_eq!(csf.text("JIM:Pausing"), "일시 중지 중...");

        assert_eq!(csf.text("JIM:Resuming"), "Resuming...");
        assert_eq!(catalog.text("JIM:Resuming"), Some("Resuming..."));
    }

    #[test]
    fn language_file_changes_change_the_watch_stamp() {
        let dir = std::env::temp_dir().join(format!("jim-i18n-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("jimao.ko.ini");
        std::fs::write(&file, "[Language]\nName=Test\n").unwrap();
        let before = language_file_stamp(Some(&dir), None);
        assert_eq!(before.len(), 1);
        assert!(before[0].0.ends_with("jimao.ko.ini"));

        std::fs::write(dir.join("other.ini"), "x").unwrap();
        std::fs::write(dir.join("jimao.zh-CN.ini"), "[Language]\nName=Chinese\n").unwrap();
        assert_eq!(language_file_stamp(Some(&dir), None), before);

        std::fs::write(&file, "[Language]\nName=Test\n[Strings]\nJIM:ChooseMap=S\n").unwrap();
        assert_ne!(language_file_stamp(Some(&dir), None), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn language_source_reports_retired_brand_in_keys_and_values() {
        let brand = concat!("Ve", "Ra");
        let source = format!(
            "[Strings]\n{brand}:Old=Old key\nJIM:Pausing=Powered by {brand}\nJIM:Summary=Average of several results\nGUI:Test=Break\\n{brand}\n"
        );

        assert_eq!(retired_brand_lines(&source).collect::<Vec<_>>(), [2, 3, 5]);
        let report = check("jimao.en.ini", &source);
        assert_eq!(
            report.problems,
            [
                "line 2: correct the retired branding in the language source",
                "line 3: correct the retired branding in the language source",
                "line 5: correct the retired branding in the language source",
            ]
        );
        assert!(!report.complete());
    }

    #[test]
    fn language_overrides_with_retired_brand_do_not_replace_clean_sources() {
        let root =
            std::env::temp_dir().join(format!("jim-i18n-retired-brand-{}", std::process::id()));
        let installed = root.join("installed");
        let settings = root.join("settings");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::create_dir_all(&settings).unwrap();
        let brand = concat!("VE", "RA");
        let contaminated = format!("[Language]\nName=English\n[Strings]\nJIM:Pausing={brand}\n");
        let subtitle = format!("\u{feff}subtitle\n{brand}");
        let subtitle: Vec<u8> = subtitle.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(subtitle_retired_brand_line(&subtitle), Some(2));
        for dir in [&installed, &settings] {
            std::fs::write(dir.join("jimao.en.ini"), &contaminated).unwrap();
            std::fs::write(dir.join("jimao.ko.subtitles.txt"), &subtitle).unwrap();
        }

        let languages = languages_from(Some(&installed), Some(&settings));
        let catalog = Catalog::new(languages);
        assert_eq!(catalog.text("JIM:Pausing"), Some("Pausing..."));
        let korean = catalog.find("ko").unwrap();
        assert_eq!(korean.subtitles, None);
        assert_eq!(
            std::fs::read_to_string(settings.join("jimao.en.ini")).unwrap(),
            contaminated
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn checkout_language_files_replace_the_loaded_tag() {
        let root = std::env::temp_dir().join(format!("jim-i18n-source-{}", std::process::id()));
        let settings = root.join("settings");
        let source = root.join("source");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            settings.join("jimao.ko.ini"),
            "[Language]\nName=Settings\n[Strings]\nJIM:ChooseMap=Settings\n",
        )
        .unwrap();
        std::fs::write(
            source.join("jimao.ko.ini"),
            "[Language]\nName=Source\n[Strings]\nJIM:ChooseMap=Source\n",
        )
        .unwrap();
        let languages = languages_with_source(Some(&settings), Some(&source));
        let korean = languages
            .iter()
            .find(|language| language.tag == "ko")
            .unwrap();
        assert_eq!(
            korean.strings.get("JIM:CHOOSEMAP").map(String::as_str),
            Some("Source")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn string_keys_replace_every_label_including_jim_labels() {
        let file = "[Strings]\nGUI:Ok=확인\nJIM:Pausing=일시 중지 중...\n";
        let catalog = catalog_with("zh-CN", file);
        let mut csf = test_csf(&[("GUI:Ok", "OK"), ("TXT_MONEY_FORMAT", "%s $%d")]);
        apply_catalog(&catalog, &mut csf, true);
        assert_eq!(csf.text("GUI:Ok"), "GUI:OK");
        assert_eq!(csf.text("TXT_MONEY_FORMAT"), "TXT_MONEY_FORMAT");
        assert_eq!(csf.text("JIM:Pausing"), "JIM:PAUSING");
    }

    #[test]
    fn plural_forms_follow_the_language_rules() {
        let english = "[Strings]\nJIM:Behind[one]={count} frame behind\nJIM:Behind[other]={count} frames behind\n";
        let catalog = Catalog::new(vec![language("en", english)]);
        let text = |count: u32| catalog.plural("JIM:BEHIND", count.into()).unwrap();
        assert_eq!(text(1), "{count} frame behind");
        assert_eq!(text(2), "{count} frames behind");

        let russian =
            "[Strings]\nJIM:Behind[one]=один\nJIM:Behind[few]=несколько\nJIM:Behind[many]=много\n";
        let mut catalog = Catalog::new(vec![language("en", english), language("ru", russian)]);
        catalog.selected = catalog.languages[1].clone();
        let text = |count: u32| catalog.plural("JIM:BEHIND", count.into()).unwrap();
        assert_eq!(
            [text(1), text(3), text(5), text(21)],
            ["один", "несколько", "много", "один"]
        );
    }

    #[test]
    fn the_system_language_picks_the_closest_file() {
        let available = ["en", "zh-CN", "pt-BR", "pt-PT"];
        let pick = |preferred: &[&str]| best_match(&available, preferred.iter().copied());
        assert_eq!(pick(&["zh-Hans-CN"]), Some(1));
        assert_eq!(pick(&["zh_CN.UTF-8"]), Some(1));
        assert_eq!(pick(&["pt-PT", "en-US"]), Some(3));
        assert_eq!(pick(&["pt-BR"]), Some(2));

        assert_eq!(pick(&["fi-FI", "en-GB"]), Some(0));
        assert_eq!(pick(&["fi-FI"]), None);
    }

    #[test]
    fn only_english_and_korean_are_loaded_as_interface_languages() {
        let root =
            std::env::temp_dir().join(format!("jim-i18n-unsupported-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("jimao.zh-CN.ini"), "[Language]\nName=Chinese\n").unwrap();
        // 한자 범위의 첫 부호. 영어 언어 파일에 한자가 있으면 그 파일을 건너뛴다.
        let han = char::from_u32(0x4E00).unwrap();
        std::fs::write(
            root.join("jimao.en.ini"),
            format!("[Strings]\nJIM:Pausing={han}\n"),
        )
        .unwrap();
        let languages = languages_from(None, Some(&root));
        let catalog = Catalog::new(languages);
        assert_eq!(
            catalog
                .languages
                .iter()
                .map(|item| item.tag.as_str())
                .collect::<Vec<_>>(),
            ["en", "ko"]
        );
        assert_eq!(catalog.text("JIM:Pausing"), Some("Pausing..."));
        assert_eq!(
            preferred_interface_language(None, ["zh-CN"].into_iter()),
            "en"
        );
        assert_eq!(
            preferred_interface_language(None, ["ko-KP"].into_iter()),
            "ko"
        );
        assert_eq!(
            preferred_interface_language(Some("zh-TW"), ["ko"].into_iter()),
            "en"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn known_english_fallback_replaces_imported_han_without_rewriting_custom_labels() {
        let catalog = catalog_with("ko", "[Language]\nName=조선어\n");
        // 한자 범위의 부호. 알려진 영어 레이블만 바꾸고, 사용자 레이블의 한자는 그대로 둔다.
        let han = char::from_u32(0x4E00).unwrap().to_string();
        let custom = char::from_u32(0x4E01).unwrap().to_string();
        let mut csf = test_csf(&[("GUI:Save", &han), ("Name:Custom", &custom)]);
        apply_catalog(&catalog, &mut csf, false);
        assert_eq!(csf.text("GUI:Save"), "Save");
        assert_eq!(csf.text("Name:Custom"), custom);
    }

    #[test]
    fn the_pseudo_language_keeps_values_and_formats() {
        assert_eq!(pseudo("Rank {rank}, %d%%"), "[Ŕåñķ {rank}, %d%% ~~]");
        assert_eq!(pseudo("OK"), "[ÖĶ ~]");
        assert_eq!(pseudo("A"), "[Å]");
        assert_eq!(pseudo(""), "");
        assert_eq!(pseudo(" "), " ");
    }

    #[test]
    fn a_language_file_name_without_a_tag_has_none() {
        assert_eq!(check("jimao.ini", "").tag, None);
        assert_eq!(check("JIMAO.INI", "").tag, None);
        assert_eq!(check("JIMAO.de.INI", "").tag.as_deref(), Some("de"));
    }

    #[test]
    fn the_check_lists_untranslated_texts_missing_forms_and_values() {
        let file = "[Language]\nName=Русский\n[Strings]\nJIM:LobbyInGameRooms[one]={count} в комнате\nJIM:PlayersOnline=Игроки\nJIM:Bogus=?\nNoEquals\n";
        assert!(!check("russian.ini", file).complete());
        let report = check("jimao.ru.ini", file);
        assert!(!report.complete());
        assert!(
            report
                .untranslated
                .iter()
                .any(|(label, _)| label == "JIM:Pausing")
        );
        assert!(
            report
                .missing_forms
                .contains(&"JIM:LobbyInGameRooms[few]".to_owned())
        );
        assert!(
            report
                .placeholders
                .iter()
                .any(|line| line.contains("JIM:PLAYERSONLINE, needs {count}"))
        );
        assert_eq!(report.unknown.len(), 1);
        assert_eq!(report.problems.len(), 1);
    }

    #[test]
    fn a_language_reads_right_to_left_when_its_texts_do() {
        let arabic = "[Language]\nName=العربية\n[Strings]\nGUI:Ok=موافق\n\
                      JIM:Joined={name} انضم\nJIM:Brand=JIMAO\n";
        assert!(Language::from_file("ar", arabic).right_to_left);
        assert!(
            check("jimao.ar.ini", arabic)
                .to_string()
                .contains("reads right to left")
        );
        for (tag, text) in shipped::FILES {
            let right_to_left = Language::from_file(tag, text).right_to_left;
            assert_eq!(right_to_left, *tag == "ar", "{tag}");
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn shipped_languages_are_complete() {
        for (tag, text) in shipped::FILES {
            let report = check(&format!("jimao.{tag}.ini"), text);
            assert!(report.complete(), "{report}");
        }
    }
}
