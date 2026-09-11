use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use crate::util::file_system;

pub(crate) const LIST_NAME: &str = "mod-files.txt";

const HEADER: &str = "JIMAO mod files 1";

const LIST_LIMIT: u64 = 16 * 1024 * 1024;

const FILES_DEPTH: usize = 6;

const UNCOMPARED: [&str; 3] = [
    "MOD.INI",
    crate::ui::match_layout::FILE_NAME,
    "MOD-FILES.TXT",
];

const HD_ART_FOLDER: &str = "HD_ART";

pub(crate) fn uncompared(name: &str) -> bool {
    UNCOMPARED.contains(&name_key(name).as_str())
}

const SHOWN_KINDS: [&str; 19] = [
    "CSF", "FNT", "BIK", "VQA", "PCX", "PNG", "JPG", "JPEG", "BMP", "GIF", "ICO", "TXT", "MD",
    "PDF", "RTF", "HTM", "HTML", "URL", "LOG",
];

const SHOWN_NAMES: [&str; 1] = ["MOUSE.SHA"];

fn only_shown(key: &str) -> bool {
    let name = key.rsplit('/').next().unwrap_or(key);
    SHOWN_NAMES.contains(&name)
        || name
            .rsplit_once('.')
            .is_some_and(|(_, kind)| SHOWN_KINDS.contains(&kind))
}

const FILES_LIMIT: usize = 50_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {

    path: String,

    key: String,

    size: u64,
    digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct FileList {
    entries: Vec<Entry>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Differences {

    pub(crate) changed: Vec<String>,

    pub(crate) missing: Vec<String>,

    pub(crate) extra: Vec<String>,
}

impl Differences {
    fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.missing.is_empty() && self.extra.is_empty()
    }
}

pub(crate) fn read_for_match(dir: &Path) -> std::io::Result<Checked> {
    check(dir, &AtomicBool::new(false))
}

impl FileList {

    fn scan(dir: &Path, stop: &AtomicBool) -> std::io::Result<Self> {
        let mut files = Vec::new();
        collect_files(dir, ("", ""), FILES_DEPTH, &mut files)?;
        let mut entries = Vec::with_capacity(files.len());
        for (path, key, at) in files {
            if UNCOMPARED.contains(&key.as_str()) {
                continue;
            }
            if stop.load(Ordering::Relaxed) {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let (size, digest) = file_digest(&at)?;
            entries.push(Entry {
                path,
                key,
                size,
                digest,
            });
        }
        Ok(Self::sorted(entries))
    }

    fn sorted(mut entries: Vec<Entry>) -> Self {
        entries.sort_by(|a, b| (&a.key, &a.digest).cmp(&(&b.key, &b.digest)));
        Self { entries }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        let mut all = crate::util::sha256::Sha256::new();
        all.update(b"JIMAO mod files v1\0");
        for entry in self.entries.iter().filter(|entry| !only_shown(&entry.key)) {
            all.update(&(entry.key.len() as u64).to_le_bytes());
            all.update(entry.key.as_bytes());
            all.update(&entry.digest);
        }
        all.finalize()
    }

    pub(crate) fn code(&self) -> String {
        let [a, b, c, d, ..] = self.digest();
        format!("{a:02X}{b:02X}-{c:02X}{d:02X}")
    }

    fn text(&self) -> Option<String> {
        use std::fmt::Write;
        let mut text = format!("{HEADER}\n");
        for entry in &self.entries {
            if !listable(&entry.path) {
                return None;
            }
            for byte in entry.digest {
                let _ = write!(text, "{byte:02x}");
            }
            let _ = writeln!(text, " {} {}", entry.size, entry.path);
        }
        Some(text)
    }

    fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .enumerate()
            .filter(|(_, line)| !line.is_empty());
        if lines.next().map(|(_, line)| line.trim_end()) != Some(HEADER) {
            return Err(format!("the first line is not {HEADER:?}"));
        }
        let mut entries = Vec::with_capacity(lines.size_hint().0);
        for (index, line) in lines {
            if entries.len() == FILES_LIMIT {
                return Err("it names too many files".into());
            }
            let entry = parse_line(line).ok_or_else(|| format!("line {} is no file", index + 1))?;
            entries.push(entry);
        }
        Ok(Self::sorted(entries))
    }

    fn read(dir: &Path) -> Option<Result<Self, String>> {
        let path = crate::util::case_insensitive_path::find(dir, LIST_NAME)?;
        let small_file = file_system::metadata(&path)
            .is_ok_and(|file| file.is_file() && file.len() <= LIST_LIMIT);
        if !small_file {
            return Some(Err("it is no file, or too large".into()));
        }
        let read = file_system::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".into()))
            .and_then(|text| Self::parse(&text));
        Some(read)
    }

    pub(crate) fn write(&self, dir: &Path) -> std::io::Result<PathBuf> {
        let text = self
            .text()
            .ok_or_else(|| std::io::Error::other("a file's name cannot be written in the list"))?;
        let path = crate::util::case_insensitive_path::find(dir, LIST_NAME)
            .unwrap_or_else(|| dir.join(LIST_NAME));
        if std::fs::symlink_metadata(&path).is_ok_and(|there| !there.is_file()) {
            return Err(std::io::Error::other("mod-files.txt is not a plain file"));
        }
        file_system::write(&path, text)?;
        Ok(path)
    }

    fn differences(&self, found: &Self) -> Differences {
        let mut out = Differences::default();
        let (mut listed, mut found) = (self.entries.as_slice(), found.entries.as_slice());
        loop {
            let key = match (listed.first(), found.first()) {
                (Some(a), Some(b)) => (&a.key).min(&b.key),
                (Some(only), None) | (None, Some(only)) => &only.key,
                (None, None) => break,
            };
            let under_key = |entries: &[Entry]| {
                entries
                    .iter()
                    .position(|entry| &entry.key != key)
                    .unwrap_or(entries.len())
            };
            let (listed_here, listed_rest) = listed.split_at(under_key(listed));
            let (found_here, found_rest) = found.split_at(under_key(found));
            let (only_listed, only_found) = unmatched(listed_here, found_here);
            let pairs = only_listed.len().min(only_found.len());
            let paths = |entries: &[&Entry]| -> Vec<String> {
                entries.iter().map(|entry| entry.path.clone()).collect()
            };
            out.changed.extend(paths(&only_found[..pairs]));
            out.missing.extend(paths(&only_listed[pairs..]));
            out.extra.extend(paths(&only_found[pairs..]));
            (listed, found) = (listed_rest, found_rest);
        }
        out
    }
}

fn unmatched<'a>(a: &'a [Entry], b: &'a [Entry]) -> (Vec<&'a Entry>, Vec<&'a Entry>) {
    let (mut only_a, mut only_b) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].digest.cmp(&b[j].digest) {
            std::cmp::Ordering::Equal => (i, j) = (i + 1, j + 1),
            std::cmp::Ordering::Less => {
                only_a.push(&a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                only_b.push(&b[j]);
                j += 1;
            }
        }
    }
    only_a.extend(&a[i..]);
    only_b.extend(&b[j..]);
    (only_a, only_b)
}

fn listable(path: &str) -> bool {
    path.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.contains(['\\', ':'])
            && !part.chars().any(char::is_control)
    })
}

fn parse_line(line: &str) -> Option<Entry> {
    let (hex, rest) = line.split_once(' ')?;
    let (size, path) = rest.split_once(' ')?;
    if hex.len() != 64 || !hex.is_ascii() || size.len() > 20 || !listable(path) {
        return None;
    }
    let mut digest = [0; 32];
    for (byte, pair) in digest.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    if !size.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(Entry {
        key: path.split('/').map(name_key).collect::<Vec<_>>().join("/"),
        path: path.to_owned(),
        size: size.parse().ok()?,
        digest,
    })
}

fn collect_files(
    dir: &Path,
    prefix: (&str, &str),
    depth: usize,
    files: &mut Vec<(String, String, PathBuf)>,
) -> std::io::Result<()> {
    for entry in file_system::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
            continue;
        };
        if crate::app::mods::left_by_a_system(&name) {
            continue;
        }
        let spelled = format!("{}{name}", prefix.0);
        let key = format!("{}{}", prefix.1, name_key(&name));
        let Ok(kind) = file_system::metadata(&path) else {
            continue;
        };
        if kind.is_dir() {

            if prefix.1.is_empty() && key == HD_ART_FOLDER {
                continue;
            }
            if depth > 0 {
                let below = (format!("{spelled}/"), format!("{key}/"));
                collect_files(&path, (&below.0, &below.1), depth - 1, files)?;
            }
        } else if kind.is_file() {
            if files.len() == FILES_LIMIT {
                return Err(std::io::Error::other("the mod has too many files"));
            }
            files.push((spelled, key, path));
        }
    }
    Ok(())
}

fn name_key(name: &str) -> String {
    if name.is_ascii() {
        name.to_ascii_uppercase()
    } else {
        "\u{fffd}".to_owned()
    }
}

fn file_digest(path: &Path) -> std::io::Result<(u64, [u8; 32])> {
    let mut digest = crate::util::sha256::Sha256::new();

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        let bytes = file_system::read_shared(path)?;
        digest.update(&bytes);
        Ok((bytes.len() as u64, digest.finalize()))
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::io::Read;
        let mut file = std::fs::File::open(path)?;
        let mut piece = vec![0; 1 << 16];
        let mut size = 0;
        loop {
            match file.read(&mut piece)? {
                0 => return Ok((size, digest.finalize())),
                read => {
                    size += read as u64;
                    digest.update(&piece[..read]);
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Against {

    NoList,

    BadList,

    Same,
    Differs(Differences),
}

#[derive(Debug)]
pub(crate) struct Checked {
    pub(crate) found: FileList,
    pub(crate) against: Against,
}

fn check(dir: &Path, stop: &AtomicBool) -> std::io::Result<Checked> {
    let found = FileList::scan(dir, stop)?;
    let against = match FileList::read(dir) {
        None => Against::NoList,
        Some(Err(reason)) => {
            log::warn!(
                "{}: not a file list: {reason}",
                dir.join(LIST_NAME).display()
            );
            Against::BadList
        }
        Some(Ok(listed)) => {
            let differences = listed.differences(&found);
            for (what, paths) in [
                ("changed", &differences.changed),
                ("missing", &differences.missing),
                ("not in the list", &differences.extra),
            ] {
                for path in paths {
                    log::info!("{}: {what}: {path}", dir.display());
                }
            }
            if differences.is_empty() {
                Against::Same
            } else {
                Against::Differs(differences)
            }
        }
    };
    Ok(Checked { found, against })
}

pub(crate) struct PageCheck {

    pub(crate) title: String,
    pub(crate) dir: PathBuf,
    pub(crate) step: Step,
}

pub(crate) enum Step {

    Reading {
        stop: Arc<AtomicBool>,
        result: Receiver<std::io::Result<Checked>>,
    },

    Offered(FileList),
}

pub(crate) fn start(title: String, dir: PathBuf) -> std::io::Result<PageCheck> {
    let stop = Arc::new(AtomicBool::new(false));
    let (send, result) = channel();
    let (thread_dir, thread_stop) = (dir.clone(), Arc::clone(&stop));
    std::thread::Builder::new()
        .name("mod-check".into())
        .spawn(move || {

            let checked =
                crate::util::mod_package::ModFolder::open(&thread_dir, Some(&thread_stop))
                    .and_then(|dir| check(&dir, &thread_stop));
            let _ = send.send(checked);
        })?;
    Ok(PageCheck {
        title,
        dir,
        step: Step::Reading { stop, result },
    })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn folder(label: &str) -> (PathBuf, impl Fn(&str, &[u8])) {
        let root =
            std::env::temp_dir().join(format!("jim-mod-files-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let at = root.clone();
        let write = move |path: &str, bytes: &[u8]| {
            let path = at.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        (root, write)
    }

    fn checked(dir: &Path) -> Checked {
        check(dir, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn a_mods_files_digest_follows_what_the_files_hold_not_their_spelling_or_the_mods_name() {
        let (root, write) = folder("digest");
        write("One/rulesmd.ini", b"[General]\n");
        write("One/Maps/frozen.yrm", b"map");
        write("One/mod.ini", b"[Mod]\nName=One\n");

        write("Two/RULESMD.INI", b"[General]\n");
        write("Two/maps/Frozen.YRM", b"map");
        write("Two/mod.ini", b"[Mod]\nName=Two\nAbout=A copy.\n");
        write("Two/.DS_Store", b"x");
        write("Two/jimui.ini", b"[Layouts]\n");
        write("Two/Mod-Files.txt", b"anything");
        let digest = |folder: &str| checked(&root.join(folder)).found.digest();
        assert_eq!(digest("One"), digest("Two"));

        write("One/Maps/caf\u{e9}.yrm", b"second map");
        write("Two/maps/cafe\u{301}.yrm", b"second map");
        #[cfg(unix)]
        std::os::unix::fs::symlink("nowhere", root.join("Two").join("gone.shp")).unwrap();
        assert_eq!(digest("One"), digest("Two"));

        write("Two/maps/Frozen.YRM", b"mop");
        assert_ne!(digest("One"), digest("Two"));
        write("Two/maps/Frozen.YRM", b"map");
        write("Two/tank.vxl", b"");
        assert_ne!(digest("One"), digest("Two"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_mods_digest_leaves_out_what_only_shows_plays_or_tells() {
        let (root, write) = folder("shown");
        for folder in ["One", "Two"] {
            write(&format!("{folder}/rulesmd.ini"), b"[General]\n");
            write(&format!("{folder}/ra2md.csf"), folder.as_bytes());
        }
        for path in [
            "game.fnt",
            "intro.bik",
            "Movies/ending.VQA",
            "glsl.pcx",
            "Resources/logo.png",
            "Mouse.sha",
            "Readme.TXT",
            "debug.log",
        ] {
            write(&format!("Two/{path}"), b"shown");
        }
        let found = |folder: &str| checked(&root.join(folder)).found;
        assert_eq!(found("One").digest(), found("Two").digest());
        assert_eq!(found("One").code(), found("Two").code());
        assert_eq!((found("One").len(), found("Two").len()), (2, 10));

        for path in ["Two/theme.wav", "Two/unittem.pal", "Two/tank.sha"] {
            write(path, b"read");
            assert_ne!(found("One").digest(), found("Two").digest(), "{path}");
            std::fs::remove_file(root.join(path)).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_hd_art_pack_is_neither_compared_nor_listed() {
        let (root, write) = folder("hd-art");
        write(
            "One/rulesmd.ini",
            b"[General]
",
        );
        write(
            "Two/rulesmd.ini",
            b"[General]
",
        );
        write("Two/hd_art/pack/0123456789abcdef.png", b"picture");
        write("Two/HD_ART/pack/terrain/fedcba9876543210.png", b"picture");
        let found = |folder: &str| checked(&root.join(folder)).found;
        assert_eq!(found("One").digest(), found("Two").digest());
        assert_eq!((found("One").len(), found("Two").len()), (1, 1));

        write("Two/Art/hd_art/tank.vxl", b"model");
        assert_ne!(found("One").digest(), found("Two").digest());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_mods_list_names_the_changed_the_missing_and_the_extra_file() {
        let (root, write) = folder("list");
        write("rulesmd.ini", b"[General]\n");
        write("Maps/frozen.yrm", b"map");
        write("Art/tank.vxl", b"voxel");
        write("mod.ini", b"[Mod]\nName=One\n");
        let made = checked(&root);
        assert_eq!(made.against, Against::NoList);
        assert_eq!(made.found.len(), 3);
        let list = made.found.write(&root).unwrap();
        assert_eq!(list, root.join(LIST_NAME));

        std::fs::rename(root.join("rulesmd.ini"), root.join("RulesMD.ini")).unwrap();
        write("mod.ini", b"[Mod]\nName=Other\n");
        let same = checked(&root);
        assert_eq!(same.against, Against::Same);
        assert_eq!(same.found.code(), made.found.code());
        assert_eq!(same.found.code().len(), 9);

        write("Maps/frozen.yrm", b"mop");
        std::fs::remove_file(root.join("Art").join("tank.vxl")).unwrap();
        write("notes.txt", b"mine");
        assert_eq!(
            checked(&root).against,
            Against::Differs(Differences {
                changed: vec!["Maps/frozen.yrm".into()],
                missing: vec!["Art/tank.vxl".into()],
                extra: vec!["notes.txt".into()],
            })
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_that_is_no_list_is_refused_and_read_as_none() {
        let (root, write) = folder("bad");
        write("rulesmd.ini", b"[General]\n");
        let digest = "0".repeat(64);
        for bad in [
            String::new(),
            "rulesmd.ini".into(),
            "JIMAO mod files 2\n".into(),
            format!("{HEADER}\n{digest} 10 ../rulesmd.ini\n"),
            format!("{HEADER}\n{digest} 10 /etc/passwd\n"),
            format!("{HEADER}\n{digest} 10 C:\\rulesmd.ini\n"),
            format!("{HEADER}\n{digest} -1 rulesmd.ini\n"),
            format!("{HEADER}\n{} 10 rulesmd.ini\n", "g".repeat(64)),
            format!("{HEADER}\n{}\n", "\u{e9}".repeat(40)),
        ] {
            write(LIST_NAME, bad.as_bytes());
            assert_eq!(checked(&root).against, Against::BadList, "{bad:?}");
        }
        write(LIST_NAME, &[0xff, 0xfe, 0x00]);
        assert_eq!(checked(&root).against, Against::BadList);

        #[cfg(unix)]
        {
            let (outside, list) = (root.join("Art").join("kept.txt"), root.join(LIST_NAME));
            write("Art/kept.txt", b"kept");
            std::fs::remove_file(&list).unwrap();
            std::os::unix::fs::symlink(&outside, &list).unwrap();
            assert!(checked(&root).found.write(&root).is_err());
            assert_eq!(std::fs::read(&outside).unwrap(), b"kept");
            std::fs::remove_file(&list).unwrap();
            std::fs::remove_file(&outside).unwrap();
        }

        let good = FileList::scan(&root, &AtomicBool::new(false)).unwrap();
        let text = good.text().unwrap().replace('\n', "\r\n");
        write(LIST_NAME, format!("\u{feff}{text}").as_bytes());
        assert_eq!(checked(&root).against, Against::Same);
        std::fs::remove_dir_all(root).unwrap();
    }
}
