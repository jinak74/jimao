use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set(path: PathBuf) -> bool {
    DATA_DIR.set(path).is_ok()
}

pub fn get() -> Option<&'static Path> {
    DATA_DIR.get().map(PathBuf::as_path)
}

pub fn packaged_resource_dir(program_dir: &Path, name: &str) -> Option<PathBuf> {
    ["", "../Resources", "../share/jimao", "../lib/JIMAO"]
        .into_iter()
        .map(|parent| program_dir.join(parent).join(name))
        .find(|dir| dir.is_dir())
}
