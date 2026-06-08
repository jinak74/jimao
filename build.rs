#[path = "src/app/shell_network_setup/network_build.rs"]
mod network_build;
#[path = "src/ice_build.rs"]
mod ice_build;
#[path = "src/util/sha256.rs"]
mod sha256;
#[path = "src/i18n/source_brand.rs"]
mod source_brand;
#[path = "src/test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    test_group_cfgs::emit();
    multiplayer_build_identity();
    source_location();
    shipped_languages();

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets target OS");
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").expect("Cargo sets target arch");
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if !(target_arch == "wasm32" && target_os == "unknown") {
        updater_config();
    }
    if let Some(argument) = game_stack_link_arg(&target_os, &target_env) {
        println!("cargo::rustc-link-arg-bin=jimao={argument}");
    }
    if target_os == "windows" {
        embed_windows_resources();
    }
}

fn updater_config() {
    println!("cargo::rerun-if-env-changed=JIMAO_UPDATE_URL");
    let base_url = std::env::var("JIMAO_UPDATE_URL").ok();
    let (public_key, version) = if base_url.as_deref().is_some_and(|url| !url.trim().is_empty()) {
        (
            release_metadata("JIMAO_UPDATE_KEY", ".github/release/update-key.pub"),
            release_metadata("JIMAO_UPDATER_VERSION", ".github/release/updater-version"),
        )
    } else {
        (None, None)
    };
    let config = format!(
        "const UPDATE_URL: Option<&str> = {base_url:?};\n\
         const UPDATE_KEY: Option<&str> = {public_key:?};\n\
         const UPDATER_VERSION: Option<&str> = {version:?};\n"
    );
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    std::fs::write(out.join("updater_config.rs"), config).expect("write updater_config.rs");
}

fn release_metadata(variable: &str, path: &str) -> Option<String> {
    println!("cargo::rerun-if-env-changed={variable}");
    if let Ok(value) = std::env::var(variable) {
        return Some(value);
    }
    println!("cargo::rerun-if-changed={path}");
    match std::fs::read_to_string(path) {
        Ok(value) => Some(value),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => panic!("cannot read {path}: {err}"),
    }
}

fn multiplayer_build_identity() {
    use std::path::{Path, PathBuf};
    fn sources(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("read build source directory") {
            let entry = entry.expect("read build source entry");
            let kind = entry.file_type().expect("read build source type");
            if kind.is_dir() {
                sources(&entry.path(), files);
            } else if kind.is_file() && !entry.file_name().to_string_lossy().starts_with('.') {
                files.push(entry.path());
            }
        }
    }
    let root =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"));
    let mut files = Vec::new();
    for directory in ["src", "server/jol-protocol/src", "server/jol-transport/src"] {
        println!("cargo::rerun-if-changed={directory}");
        sources(&root.join(directory), &mut files);
    }
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "src/Cargo.toml",
        "build.rs",
        "server/jol-protocol/Cargo.toml",
        "server/jol-transport/Cargo.toml",
    ] {
        println!("cargo::rerun-if-changed={file}");
        files.push(root.join(file));
    }
    files.sort();
    let mut input = b"JIMAO multiplayer build v1\0".to_vec();
    for file in files {
        network_build::add_source(
            &mut input,
            &file
                .strip_prefix(&root)
                .expect("source below root")
                .to_string_lossy(),
            &std::fs::read(&file).expect("read multiplayer build source"),
        );
    }
    for (name, _, digest) in ice_build::identities(&root.join("data/terrain")) {
        network_build::add_source(&mut input, &format!("Terrain/{name}"), sha256::digest_hex(digest).as_bytes());
    }
    let variables = std::env::vars().map(|(name, _)| name);
    for feature in network_build::add_features(&mut input, variables) {
        println!("cargo::rerun-if-env-changed={feature}");
    }
    println!(
        "cargo::rustc-env=JIMAO_NETWORK_BUILD={}",
        sha256::sha256_hex(&input)
    );
}

fn source_location() {
    println!("cargo::rerun-if-env-changed=JIMAO_COMMIT");
    let commit = std::env::var("JIMAO_COMMIT")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let source = if commit.is_empty() {
        "".to_owned()
    } else {
        format!("")
    };
    println!("cargo::rustc-env=JIMAO_SOURCE={source}");
    println!("cargo::rustc-env=JIMAO_BUILD_COMMIT={commit}");
}

fn shipped_languages() {
    const DIRECTORY: &str = "src/i18n";
    println!("cargo::rerun-if-changed={DIRECTORY}");
    println!("cargo::rerun-if-env-changed=JIMAO_LANGUAGE_FOLDER");
    println!("cargo::rustc-check-cfg=cfg(language_folder)");
    let mut tags: Vec<String> = std::fs::read_dir(DIRECTORY)
        .expect("read src/i18n")
        .filter_map(|entry| {
            let entry = entry.expect("read src/i18n entry");
            let name = entry.file_name();
            let name = name.to_str()?;
            let language_file = name.strip_prefix("jimao.")?;
            let tag = language_file.split('.').next()?;
            let path = entry.path();
            if language_file.ends_with(".ini") {
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                if let Some(line) = source_brand::retired_brand_lines(&text).next() {
                    panic!("{}:{line}: correct the retired branding in the language source", path.display());
                }
                if source_brand::interface_language_tag(tag).is_some()
                    && let Some(line) = source_brand::han_line(&text)
                {
                    panic!("{}:{line}: replace Han text in the active language source", path.display());
                }
            } else if language_file.ends_with(".subtitles.txt") {
                let bytes = std::fs::read(&path)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                if let Some(line) = source_brand::subtitle_retired_brand_line(&bytes) {
                    panic!("{}:{line}: correct the retired branding in the language source", path.display());
                }
                if source_brand::interface_language_tag(tag).is_some()
                    && let Some(line) = source_brand::subtitle_han_line(&bytes)
                {
                    panic!("{}:{line}: replace Han text in the active subtitle source", path.display());
                }
            }
            language_file.strip_suffix(".ini")?;
            source_brand::interface_language_tag(tag)
        })
        .map(str::to_owned)
        .collect();
    tags.sort_by_key(|tag| (tag != "en", tag.clone()));
    assert_eq!(
        tags.iter().map(String::as_str).collect::<Vec<_>>(),
        source_brand::INTERFACE_LANGUAGES,
        "src/i18n needs the English and Korean language sources"
    );
    if std::env::var_os("JIMAO_LANGUAGE_FOLDER").is_some() {
        println!("cargo::rustc-cfg=language_folder");
    }
    let mut code = String::from("pub(super) const FILES: &[(&str, &str)] = &[\n");
    for tag in &tags {
        code.push_str(&format!(
            "    ({tag:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{DIRECTORY}/jimao.{tag}.ini\"))),\n"
        ));
    }
    code.push_str("];\n");
    code.push_str("pub(super) const CAMEO_LABELS: &[(&str, &[u8])] = &[\n");
    for tag in &tags {
        let file = format!("{DIRECTORY}/jimao.{tag}.cameos");
        if std::path::Path::new(&file).exists() {
            code.push_str(&format!(
                "    ({tag:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{file}\")) as &[u8]),\n"
            ));
        }
    }
    code.push_str("];\n");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    std::fs::write(out.join("shipped_languages.rs"), code).expect("write shipped_languages.rs");
}

#[cfg(windows)]
fn embed_windows_resources() {
    const ICON_PATH: &str = "src/app/jimao-icon.ico";
    println!("cargo::rerun-if-changed={ICON_PATH}");
    println!("cargo::rerun-if-env-changed=RC_PATH");
    println!("cargo::rerun-if-env-changed=WindowsSdkVerBinPath");

    let icon_path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR"),
    )
    .join(ICON_PATH);
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(icon_path.to_str().expect("JIMAO Windows icon path is UTF-8"))
        .set("ProductName", "JIMAO")
        .set("FileDescription", "JIMAO")
        .set("OriginalFilename", "jimao.exe")
        // 서명은 MIT에서 요구하지 않는다. 서명 없는 판은 JIMAO 자체 온라인 서버에
        // 접속할 수 없다. 개작판은 자기 이름을 써야 한다. NOTICE를 본다.
        .set(
            "LegalCopyright",
            "Copyright (c) 2026 JIMAO contributors. \
             Licensed under the MIT License. \
             Use without attribution is allowed. \
             A build without attribution may not connect to JIMAO's own online servers. \
             A modified version must use its own name. \
             Not affiliated with or endorsed by Electronic Arts.",
        );
    if let Err(error) = resource.compile_for("jimao") {
        if error.kind() == std::io::ErrorKind::NotFound {
            println!("cargo::warning=Windows resource compiler unavailable: {error}");
        } else {
            panic!("compile JIMAO Windows resources: {error}");
        }
    }
}

#[cfg(not(windows))]
fn embed_windows_resources() {}

fn game_stack_link_arg(target_os: &str, target_env: &str) -> Option<String> {
    if target_os != "windows" {
        return None;
    }

    const RESERVE_BYTES: usize = 8 * 1024 * 1024;
    match target_env {
        "msvc" => Some(format!("/STACK:{RESERVE_BYTES}")),
        "gnu" => Some(format!("-Wl,--stack,{RESERVE_BYTES}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::game_stack_link_arg;

    #[test]
    fn msvc_reserves_eight_mib_without_overriding_commit() {
        assert_eq!(
            game_stack_link_arg("windows", "msvc").as_deref(),
            Some("/STACK:8388608")
        );
    }

    #[test]
    fn gnu_windows_uses_the_pe_linker_option() {
        assert_eq!(
            game_stack_link_arg("windows", "gnu").as_deref(),
            Some("-Wl,--stack,8388608")
        );
    }

    #[test]
    fn other_targets_do_not_receive_windows_linker_options() {
        for (os, environment) in [("linux", "gnu"), ("macos", ""), ("windows", "")] {
            assert_eq!(game_stack_link_arg(os, environment), None);
        }
    }
}
