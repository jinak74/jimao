use std::path::{Path, PathBuf};

use crate::asset_tools::identify;
use crate::asset_tools::report::{ErrorReport, ExtractReport};
use crate::asset_tools::sanitise_name;
use crate::assets::asset_manager::AssetManager;

const DEFAULT_OUT_ROOT: &str = "target/asset";

const EXTRACT_SUBDIR: &str = "extract";

const FALLBACK_FILE_NAME: &str = "asset";

#[derive(Debug, Clone)]
pub struct ExtractOptions {

    pub out: PathBuf,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            out: PathBuf::from(DEFAULT_OUT_ROOT),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetState {
    New,
    Overwrite,
}

pub fn run(
    asset_manager: &AssetManager,
    name: &str,
    opts: &ExtractOptions,
) -> Result<ExtractReport, ErrorReport> {
    let Some(resolved) = crate::asset_tools::locate::locate(asset_manager, name) else {
        return Err(ErrorReport {
            error: format!("asset not found: {name}"),
            hint: Some(format!(
                "run `asset find {name}` — it also reports catalogued archives that name lookup \
                 cannot reach"
            )),
        });
    };
    let source_archive = resolved.source_archive.clone();
    let mut warnings: Vec<String> = Vec::new();
    warnings.extend(resolved.catalog_warning());
    let bytes = resolved.bytes;

    let identified = identify::identify(bytes);

    let file_name = sanitise_name(name, FALLBACK_FILE_NAME);
    if file_name != name {
        warnings.push(format!(
            "asset name {name} was sanitised to {file_name} for the filesystem"
        ));
    }
    let dir = extract_dir(&opts.out);
    let path = dir.join(&file_name);

    if prepare_target(&dir, &path, name)? == TargetState::Overwrite {
        warnings.push(format!("replaced an existing file at {}", path.display()));
    }
    if bytes.is_empty() {
        warnings.push(format!(
            "{name} is a zero-length archive entry; an empty file was written"
        ));
    }

    std::fs::write(&path, bytes).map_err(|err| ErrorReport {
        error: format!("could not write {}: {err}", path.display()),
        hint: Some("pass a writable `--out` root".to_string()),
    })?;

    Ok(ExtractReport {
        asset: name.to_string(),
        source_archive,

        entry_id: format!("0x{:08X}", resolved.entry_id as u32),
        size: bytes.len(),
        format: identified.format.to_string(),
        detail: identified.detail,
        path: path.display().to_string(),
        warnings,
    })
}

fn prepare_target(dir: &Path, path: &Path, name: &str) -> Result<TargetState, ErrorReport> {
    std::fs::create_dir_all(dir).map_err(|err| ErrorReport {
        error: format!("could not create {}: {err}", dir.display()),
        hint: Some("pass a writable `--out` root".to_string()),
    })?;

    if path.is_dir() {
        return Err(ErrorReport {
            error: format!(
                "{} already exists and is a directory, so the bytes were not written",
                path.display()
            ),
            hint: Some(format!(
                "extract somewhere else: `asset extract {name} --out <DIR>`"
            )),
        });
    }

    Ok(if path.exists() {
        TargetState::Overwrite
    } else {
        TargetState::New
    })
}

fn extract_dir(out: &Path) -> PathBuf {
    let root = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    root.join(EXTRACT_SUBDIR)
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jimao-asset-extract-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_traversing_name_flattens_to_one_component() {
        assert_eq!(
            sanitise_name("../../etc/passwd", FALLBACK_FILE_NAME),
            ".._.._etc_passwd"
        );
        let dir = extract_dir(Path::new(DEFAULT_OUT_ROOT));
        let path = dir.join(sanitise_name("../../etc/passwd", FALLBACK_FILE_NAME));
        assert!(path.ends_with(".._.._etc_passwd"), "{}", path.display());

        assert_eq!(path.parent(), Some(dir.as_path()), "{}", path.display());
    }

    #[test]
    fn extract_dir_is_absolute_and_ends_with_the_extract_subdir() {
        let dir = extract_dir(Path::new(DEFAULT_OUT_ROOT));
        assert!(dir.is_absolute(), "{}", dir.display());
        assert!(dir.ends_with(EXTRACT_SUBDIR), "{}", dir.display());
    }

    #[test]
    fn a_directory_at_the_destination_is_refused() {
        let root = temp_root("collision");
        let dir = extract_dir(&root);
        let path = dir.join("rulesmd.ini");
        std::fs::create_dir_all(&path).expect("temp collision directory");

        let err = prepare_target(&dir, &path, "rulesmd.ini")
            .expect_err("a directory on the destination path is an error");
        assert!(err.error.contains("is a directory"), "{}", err.error);
        let hint = err.hint.expect("the error names the flag that helps");
        assert!(hint.contains("--out"), "{hint}");

        assert!(path.is_dir(), "{}", path.display());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_target_creates_the_directory_and_reports_an_overwrite() {
        let root = temp_root("overwrite");
        let dir = extract_dir(&root);
        let path = dir.join("rulesmd.ini");

        assert_eq!(
            prepare_target(&dir, &path, "rulesmd.ini").expect("first call creates the directory"),
            TargetState::New
        );
        assert!(dir.is_dir(), "{}", dir.display());

        std::fs::write(&path, b"[General]\n").expect("write the first extract");
        assert_eq!(
            prepare_target(&dir, &path, "rulesmd.ini").expect("second call succeeds"),
            TargetState::Overwrite
        );

        assert_eq!(
            std::fs::read(&path).expect("read back"),
            b"[General]\n".to_vec()
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
