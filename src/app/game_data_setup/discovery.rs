use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
};

use crate::assets::asset_manager::MediaArchiveMode;
use crate::i18n::tr_fill;

use super::{GameFolderCandidate, GameFolderStatus};

const MAX_CANDIDATES: usize = 16;
const MAX_LIBRARIES: usize = 32;
const MAX_LIBRARY_INDEX_BYTES: u64 = 1024 * 1024;
const MAX_ROOT_ENTRIES: usize = 4096;
const STEAM_GAME: &str = "steamapps/common/Command & Conquer Red Alert II";
const LEGACY_KEYS: [&str; 3] = [
    r"SOFTWARE\Westwood\Yuri's Revenge",
    r"SOFTWARE\Westwood\Red Alert 2 Yuri's Revenge",
    r"SOFTWARE\Westwood\Red Alert 2",
];

#[derive(Default)]
pub(super) struct ScanReport {
    pub(super) candidates: Vec<GameFolderCandidate>,
    pub(super) configured: Option<(PathBuf, Vec<String>)>,
}

pub(super) fn scan(
    configured: Option<PathBuf>,
    configured_explicitly: bool,
    media_mode: MediaArchiveMode,
    cancelled: &AtomicBool,
) -> ScanReport {
    let mut report = ScanReport::default();
    let mut seen = HashSet::new();
    if let Some(folder) = configured
        && !cancelled.load(Ordering::Relaxed)
        && automatic_local_path(&folder)
    {
        let issues = inspect(&folder, media_mode);
        if configured_explicitly || has_game_archive(&folder) || issues.is_empty() {
            seen.insert(fs::canonicalize(&folder).unwrap_or_else(|_| folder.clone()));
            report.candidates.push(row(folder.clone(), issues.clone()));
        }
        report.configured = Some((folder, issues));
    }

    for folder in candidates(cancelled) {
        if report.candidates.len() == MAX_CANDIDATES || cancelled.load(Ordering::Relaxed) {
            break;
        }
        if folder.parent().is_none()
            || !automatic_local_path(&folder)
            || !folder.is_dir()
            || !seen.insert(fs::canonicalize(&folder).unwrap_or_else(|_| folder.clone()))
        {
            continue;
        }
        report
            .candidates
            .push(row(folder.clone(), inspect(&folder, media_mode)));
    }
    report
        .candidates
        .sort_by_key(|row| !matches!(row.status, GameFolderStatus::Ready));
    report
}

fn inspect(path: &Path, media_mode: MediaArchiveMode) -> Vec<String> {
    match local_directory_entries(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return vec![error.to_string()],
    }
    crate::app::game_data_check::required_install_issues(path, media_mode)
}

fn local_directory_entries(path: &Path) -> std::io::Result<()> {
    // 전체 설치 검사기가 경로를 따라가기 전에 최상위 항목만 확인한다.
    for (index, entry) in fs::read_dir(path)?.enumerate() {
        if index == MAX_ROOT_ENTRIES {
            return Err(std::io::Error::other(tr_fill(
                "JIM:GameFolderSetupScanEntryLimit",
                &[("path", &path.display())],
            )));
        }
        let entry = entry?;
        if entry.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(std::io::Error::other(tr_fill(
                "JIM:GameFolderSetupLinkedEntry",
                &[("path", &entry.path().display())],
            )));
        }
    }
    Ok(())
}

pub(super) fn row(path: PathBuf, issues: Vec<String>) -> GameFolderCandidate {
    let status = if issues.is_empty() {
        GameFolderStatus::Ready
    } else {
        GameFolderStatus::Invalid(issues)
    };
    GameFolderCandidate { path, status }
}

fn has_game_archive(folder: &Path) -> bool {
    ["ra2.mix", "ra2md.mix"].iter().any(|name| {
        fs::symlink_metadata(folder.join(name)).is_ok_and(|info| {
            info.is_file() && info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        })
    })
}

fn candidates(cancelled: &AtomicBool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
        && automatic_local_path(parent)
        && has_game_archive(parent)
    {
        found.push(parent.to_path_buf());
    }

    for key in LEGACY_KEYS {
        if cancelled.load(Ordering::Relaxed) {
            return found;
        }
        found.extend(registry_paths(key, &["InstallPath", "InstallDir"]));
    }

    let steam_key = r"SOFTWARE\Valve\Steam";
    let mut steam_roots = registry_paths(steam_key, &["SteamPath", "InstallPath"]);
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(folder) = std::env::var_os(variable).map(PathBuf::from) {
            steam_roots.push(folder.join("Steam"));
            found.push(folder.join("EA Games/Command & Conquer Red Alert II"));
            found.push(folder.join("EA Games/Command and Conquer Red Alert II"));
        }
    }
    let mut seen_roots = HashSet::with_capacity(steam_roots.len());
    for root in steam_roots {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        if !automatic_local_path(&root) || !seen_roots.insert(root.clone()) {
            continue;
        }
        found.push(root.join(STEAM_GAME));
        let catalog = root.join("steamapps/libraryfolders.vdf");
        if automatic_local_path(&catalog)
            && let Some(text) = read_index(&catalog)
        {
            found.extend(library_paths(&text).map(|library| library.join(STEAM_GAME)));
        }
    }
    found
}

fn read_index(path: &Path) -> Option<String> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_LIBRARY_INDEX_BYTES + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > MAX_LIBRARY_INDEX_BYTES {
        return None;
    }
    String::from_utf8(data).ok()
}

fn library_paths(index: &str) -> impl Iterator<Item = PathBuf> {
    index.lines().filter_map(library_path).take(MAX_LIBRARIES)
}

fn library_path(line: &str) -> Option<PathBuf> {
    let (name, rest) = line.trim_start().strip_prefix('"')?.split_once('"')?;
    if name != "path" && (name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let (path, _) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
    let path = PathBuf::from(path.replace(r"\\", r"\"));
    // 최신 VDF의 apps 항목도 숫자 키를 사용한다. 실제 드라이브 경로만 집계한다.
    absolute_drive_letter(&path)?;
    Some(path)
}

fn registry_paths(key: &str, names: &[&str]) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(names.len());
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [0, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY] {
            for name in names {
                if let Some(path) = registry_path(hive, view, key, name) {
                    paths.push(path);
                }
            }
        }
    }
    paths
}

fn registry_path(hive: HKEY, view: u32, key: &str, name: &str) -> Option<PathBuf> {
    let wide = |value: &str| value.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(key);
    let name = wide(name);
    let mut path = vec![0u16; 32_768];
    let mut bytes = (path.len() * size_of::<u16>()) as u32;
    // 키와 이름은 널 문자가 붙은 UTF-16이며, 출력 길이는 버퍼 크기로 제한된다.
    let error = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            view | RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            std::ptr::null_mut(),
            path.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if error != 0 || bytes as usize > path.len() * size_of::<u16>() {
        return None;
    }
    let end = path
        .iter()
        .take(bytes as usize / size_of::<u16>())
        .position(|c| *c == 0)?;
    (end > 0).then(|| PathBuf::from(OsString::from_wide(&path[..end])))
}

fn absolute_drive_letter(path: &Path) -> Option<u8> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    (path.is_absolute() && !components.any(|part| part == Component::ParentDir)).then_some(letter)
}

fn automatic_local_path(path: &Path) -> bool {
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_CDROM: u32 = 5;
    const DRIVE_RAMDISK: u32 = 6;

    let Some(letter) = absolute_drive_letter(path) else {
        return false;
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // GetDriveTypeW에 전달하는 드라이브 루트는 널 문자가 붙은 UTF-16이다.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    if !matches!(
        kind,
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK
    ) {
        return false;
    }

    // 상위 폴더부터 확인해 정션을 통한 네트워크 경로 접근을 피한다.
    let ancestors: Vec<_> = path.ancestors().filter(|part| part.is_absolute()).collect();
    for part in ancestors.into_iter().rev() {
        match fs::symlink_metadata(part) {
            Ok(metadata) if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
                return false;
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            Err(_) => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_scan_rejects_remote_relative_and_parent_paths() {
        for candidate in [
            r"\\host\share\Game",
            r"\\?\UNC\host\share\Game",
            r"C:Game",
            r"C:\Games\..\Game",
        ] {
            assert!(!automatic_local_path(Path::new(candidate)), "{candidate}");
        }
    }

    #[test]
    fn steam_library_paths_handle_both_formats_and_spaces() {
        assert_eq!(
            library_path(r#"       "path"   "D:\\Steam Library\\Games""#),
            Some(PathBuf::from(r"D:\Steam Library\Games"))
        );
        assert_eq!(
            library_path(r#"       "1"      "E:\\Backup Steam""#),
            Some(PathBuf::from(r"E:\Backup Steam"))
        );
        assert_eq!(library_path(r#"       "contentid" "123""#), None);
        assert_eq!(library_path(r#"       "path"   """#), None);
    }

    #[test]
    fn steam_app_entries_do_not_use_the_library_limit() {
        let mut index = String::from("\"libraryfolders\"\n{\n\"0\"\n{\n");
        index.push_str(r#""path" "C:\\Steam""#);
        index.push_str("\n\"apps\"\n{\n");
        for app in 0..MAX_LIBRARIES {
            index.push_str(&format!("\"{app}\" \"123456\"\n"));
        }
        index.push_str("}\n}\n\"1\"\n{\n");
        index.push_str(r#""path" "D:\\Steam Library""#);
        index.push_str("\n}\n}\n");

        assert_eq!(
            library_paths(&index).collect::<Vec<_>>(),
            [
                PathBuf::from(r"C:\Steam"),
                PathBuf::from(r"D:\Steam Library")
            ]
        );
    }
}
