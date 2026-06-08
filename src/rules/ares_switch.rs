use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

type OnThisThread = PhantomData<*const ()>;

fn launch_ships_ares() -> bool {
    crate::util::ares_launch::game_ships_ares()
}

pub(crate) fn ares_way() -> bool {
    RECORDER
        .with_borrow(|recorder| recorder.ares_way)
        .unwrap_or_else(launch_ships_ares)
}

#[must_use = "the scope ends when the guard drops"]
pub struct AresWay {

    outer: Option<bool>,
    _thread: OnThisThread,
}

pub fn read_ares_way(on: bool) -> AresWay {
    AresWay {
        outer: RECORDER.with_borrow_mut(|recorder| recorder.ares_way.replace(on)),
        _thread: PhantomData,
    }
}

impl Drop for AresWay {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.ares_way = self.outer);
    }
}

#[must_use = "the scope ends when the guard drops"]
pub(crate) struct AresReads(OnThisThread);

pub(crate) fn ares_reads() -> AresReads {
    RECORDER.with_borrow_mut(|recorder| recorder.ares_depth += 1);
    AresReads(PhantomData)
}

pub(crate) fn ares_read<T>(read: impl FnOnce() -> T) -> T {
    let _ares = ares_reads();
    read()
}

impl Drop for AresReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.ares_depth -= 1);
    }
}

#[must_use = "the scope ends when the guard drops"]
pub(crate) struct NotAresReads(OnThisThread);

pub(crate) fn not_ares_reads() -> NotAresReads {
    RECORDER.with_borrow_mut(|recorder| recorder.not_ares_depth += 1);
    NotAresReads(PhantomData)
}

pub(crate) fn not_ares_read<T>(read: impl FnOnce() -> T) -> T {
    let _not_ares = not_ares_reads();
    read()
}

impl Drop for NotAresReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.not_ares_depth -= 1);
    }
}

#[must_use = "the scope ends when the guard drops"]
pub(crate) struct KratosReads(OnThisThread);

pub(crate) fn kratos_reads() -> KratosReads {
    RECORDER.with_borrow_mut(|recorder| recorder.kratos_depth += 1);
    KratosReads(PhantomData)
}

impl Drop for KratosReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.kratos_depth -= 1);
    }
}

#[must_use = "the scope ends when the guard drops"]
pub(crate) struct PhobosReads(OnThisThread);

pub(crate) fn phobos_reads() -> PhobosReads {
    RECORDER.with_borrow_mut(|recorder| recorder.phobos_depth += 1);
    PhobosReads(PhantomData)
}

impl Drop for PhobosReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.phobos_depth -= 1);
    }
}

#[must_use = "the scope ends when the guard drops"]
pub(crate) struct NpatchReads(OnThisThread);

pub(crate) fn npatch_reads() -> NpatchReads {
    RECORDER.with_borrow_mut(|recorder| recorder.npatch_depth += 1);
    NpatchReads(PhantomData)
}

impl Drop for NpatchReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.npatch_depth -= 1);
    }
}

#[derive(Default)]
struct Recorder {

    ares_way: Option<bool>,
    ares_depth: u32,

    not_ares_depth: u32,

    kratos_depth: u32,

    phobos_depth: u32,

    npatch_depth: u32,

    active: Option<KeyReads>,
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::default();
}

pub(crate) fn note_found(section: &str, key: &str) {
    RECORDER.with_borrow_mut(|recorder| {

        let reader = if recorder.not_ares_depth > 0 {
            Reader::Stock
        } else if recorder.kratos_depth > 0 {
            Reader::Kratos
        } else if recorder.phobos_depth > 0 {
            Reader::Phobos
        } else if recorder.npatch_depth > 0 {
            Reader::Npatch
        } else if recorder.ares_depth > 0 {
            Reader::Ares
        } else {
            Reader::Stock
        };
        if let Some(reads) = recorder.active.as_mut() {
            reads.note(reader, section, key);
        }
    });
}

#[derive(Clone, Copy)]
enum Reader {
    Stock,
    Ares,
    Phobos,
    Kratos,
    Npatch,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct KeyReads {
    ares: SectionKeys,
    phobos: SectionKeys,
    kratos: SectionKeys,
    npatch: SectionKeys,
    stock: SectionKeys,
}

type SectionKeys = BTreeMap<String, BTreeSet<String>>;

impl KeyReads {
    fn note(&mut self, reader: Reader, section: &str, key: &str) {
        let map = match reader {
            Reader::Stock => &mut self.stock,
            Reader::Ares => &mut self.ares,
            Reader::Phobos => &mut self.phobos,
            Reader::Kratos => &mut self.kratos,
            Reader::Npatch => &mut self.npatch,
        };
        let keys = match map.get_mut(section) {
            Some(keys) => keys,
            None => map.entry(section.to_owned()).or_default(),
        };
        if !keys.contains(key) {
            keys.insert(key.to_owned());
        }
    }

    pub(crate) fn absorb(&mut self, later: KeyReads) {
        for (map, later) in [
            (&mut self.ares, later.ares),
            (&mut self.phobos, later.phobos),
            (&mut self.kratos, later.kratos),
            (&mut self.npatch, later.npatch),
            (&mut self.stock, later.stock),
        ] {
            for (section, keys) in later {
                map.entry(section).or_default().extend(keys);
            }
        }
    }

    fn found(map: &SectionKeys, section: &str, key: &str) -> bool {
        map.get(section).is_some_and(|keys| keys.contains(key))
    }

    fn keys(map: &SectionKeys) -> impl Iterator<Item = (&str, &str)> {
        map.iter().flat_map(|(section, keys)| {
            keys.iter().map(move |key| (section.as_str(), key.as_str()))
        })
    }

    fn read_outside_ares(&self, section: &str, key: &str) -> bool {
        Self::found(&self.stock, section, key)
            || Self::found(&self.phobos, section, key)
            || Self::found(&self.kratos, section, key)
            || Self::found(&self.npatch, section, key)
    }

    fn ares_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.ares).filter(|(section, key)| !self.read_outside_ares(section, key))
    }

    pub(super) fn phobos_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.phobos).filter(|(section, key)| {
            !Self::found(&self.stock, section, key)
                && !Self::found(&self.ares, section, key)
                && !Self::found(&self.kratos, section, key)
                && !Self::found(&self.npatch, section, key)
        })
    }

    pub(super) fn kratos_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.kratos).filter(|(section, key)| {
            !Self::found(&self.stock, section, key)
                && !Self::found(&self.ares, section, key)
                && !Self::found(&self.phobos, section, key)
                && !Self::found(&self.npatch, section, key)
        })
    }

    pub(super) fn npatch_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.npatch).filter(|(section, key)| {
            !Self::found(&self.stock, section, key)
                && !Self::found(&self.ares, section, key)
                && !Self::found(&self.phobos, section, key)
                && !Self::found(&self.kratos, section, key)
        })
    }
}

pub(crate) fn record<T>(run: impl FnOnce() -> T) -> (T, KeyReads) {
    let outer = RECORDER.with_borrow_mut(|recorder| recorder.active.replace(KeyReads::default()));
    let result = run();
    let reads = RECORDER.with_borrow_mut(|recorder| {
        std::mem::replace(&mut recorder.active, outer).unwrap_or_default()
    });
    (result, reads)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresInputs {

    keys: BTreeSet<(String, String)>,
    ships_ares: bool,

    keys_off: bool,
}

impl AresInputs {
    pub(crate) fn from_passes(reads: &KeyReads, ships_ares: bool, keys_off: bool) -> Self {
        Self {

            keys: reads
                .ares_only()
                .map(|(section, key)| (section.to_owned(), key.to_owned()))
                .collect(),
            ships_ares,
            keys_off: keys_off && !ships_ares,
        }
    }

    fn deciding_key<'a>(&'a self, projection: &'a KeyReads) -> Option<(&'a str, &'a str)> {
        self.keys
            .iter()
            .map(|(section, key)| (section.as_str(), key.as_str()))
            .filter(|(section, key)| !projection.read_outside_ares(section, key))
            .chain(projection.ares_only())
            .min()
    }

    pub(crate) fn decide(&self, projection: &KeyReads) -> bool {
        if self.ships_ares {
            log::info!("Ares plays in this game: ares.mix is installed or the Ares setting is On");
            return true;
        }
        match self.deciding_key(projection) {
            Some((section, key)) if self.keys_off => {
                log::info!(
                    "Ares stays off in this game, as the Ares setting Off says: [{section}] {key} \
                     is an Ares key"
                );
                false
            }
            Some((section, key)) => {
                log::info!("Ares plays in this game: [{section}] {key} is an Ares key");
                true
            }
            None => false,
        }
    }

    pub(crate) fn kept_off(&self, projection: &KeyReads) -> bool {
        self.keys_off && self.deciding_key(projection).is_some()
    }
}
