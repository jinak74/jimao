use crate::util::{case_insensitive_path, file_system as fs};
use std::io;
use std::path::Path;

pub const SABLELINE_MAP: &str = "Sableline_Relay_16.map";
const RECEIPT: &str = ".Sableline_Relay_16.installed";

pub fn install_sableline_map(
    maps_dir: &Path,
    read_package: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let receipt = maps_dir.join(RECEIPT);
    if fs::try_exists(&receipt)? {
        return Ok(());
    }
    if case_insensitive_path::find(maps_dir, SABLELINE_MAP).is_none() {
        let bytes = read_package()?;
        fs::create_dir_all(maps_dir)?;
        write_if_absent(&maps_dir.join(SABLELINE_MAP), &bytes)?;
    }
    write_if_absent(&receipt, b"")
}

fn write_if_absent(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::write_new(path, bytes) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn install_native_map(maps_dir: &Path) -> io::Result<()> {
    let bytes = include_bytes!("../../data/maps/Sableline_Relay_16.map");
    install_sableline_map(maps_dir, || Ok(bytes.to_vec()))
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn first_launch_installs_a_complete_map_and_respects_later_removal() {
        let root = tempfile::tempdir().unwrap();
        let maps = root.path().join("Maps");
        assert!(install_sableline_map(&maps, || Err(io::ErrorKind::NotFound.into())).is_err());
        install_sableline_map(&maps, || Ok(b"packaged map".to_vec())).unwrap();
        let file = maps.join(SABLELINE_MAP);
        assert_eq!(fs::read(&file).unwrap(), b"packaged map");
        fs::remove_file(&file).unwrap();
        install_sableline_map(&maps, || panic!("map was already installed")).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn existing_copy_keeps_its_contents_and_filename() {
        let maps = tempfile::tempdir().unwrap();
        let file = maps.path().join(SABLELINE_MAP.to_ascii_lowercase());
        fs::write(&file, b"player edit").unwrap();
        install_sableline_map(maps.path(), || panic!("player already has a copy")).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"player edit");
        assert_eq!(fs::read_dir(maps.path()).unwrap().count(), 2);
    }
}
