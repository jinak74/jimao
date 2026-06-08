#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

#[path = "ice_build.rs"]
mod ice_build;

#[allow(dead_code)]
#[path = "util/sha256.rs"]
mod sha256;

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=core_build.rs");
    println!("cargo::rerun-if-changed=test_group_cfgs.rs");
    test_group_cfgs::emit();

    println!("cargo::rerun-if-changed=util/sha256.rs");
    println!("cargo::rerun-if-changed=ice_build.rs");
    let files = ice_build::identities(std::path::Path::new("../data/terrain"));
    let out =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(out.join("ice_file_identities.rs"), format!("{files:?}"))
        .expect("write ice file identities");
    std::fs::write(
        out.join("jol_simulation_identity.rs"),
        format!("{:?}", jol_simulation_identity()),
    )
    .expect("write JOL simulation identity");
}

fn jol_simulation_identity() -> [u8; 32] {
    let mut paths = Vec::new();
    for path in [
        "sim",
        "rules",
        "map",
        "assets",
        "util",
        "../data/terrain",
        "core_build.rs",
        "headless_scenario.rs",
        "skirmish_launch.rs",
        "skirmish_modes.rs",
        "rng_continuation.rs",
        "net/jol_commands.rs",
        "net/jol_frames.rs",
        "net/jol_scenario.rs",
        "Cargo.toml",
        "../Cargo.lock",
    ] {
        println!("cargo::rerun-if-changed={path}");
        collect_identity_files(Path::new(path), &mut paths);
    }
    paths.sort();
    let mut digest = sha256::Sha256::new();
    digest.update(b"JOL simulation identity\0");
    for feature in ["CARGO_FEATURE_PHOBOS", "CARGO_FEATURE_JIMX"] {
        println!("cargo::rerun-if-env-changed={feature}");
        digest.update(&[u8::from(std::env::var_os(feature).is_some())]);
    }
    for path in paths {
        let relative = path.to_string_lossy().replace('\\', "/");
        let bytes = std::fs::read(&path).expect("read simulation compatibility input");
        let normalized;
        let bytes = if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("rs" | "toml" | "lock")
        ) {
            normalized = String::from_utf8(bytes)
                .expect("simulation source is UTF-8")
                .replace("\r\n", "\n");
            normalized.as_bytes()
        } else {
            &bytes
        };
        // 파일 경계는 경로 길이와 파일 크기로 고정한다.
        digest.update(&(relative.len() as u64).to_be_bytes());
        digest.update(relative.as_bytes());
        digest.update(&(bytes.len() as u64).to_be_bytes());
        digest.update(&bytes);
    }
    digest.finalize()
}

fn collect_identity_files(path: &Path, files: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("read simulation compatibility directory") {
            collect_identity_files(
                &entry.expect("simulation compatibility entry").path(),
                files,
            );
        }
    } else if path.is_file() {
        files.push(path.to_path_buf());
    }
}
