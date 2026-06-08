pub fn emit() {
    let manifest = std::path::Path::new(
        &std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"),
    )
    .join("Cargo.toml");
    println!("cargo::rerun-if-changed={}", manifest.display());
    let text = std::fs::read_to_string(&manifest).expect("read package manifest");
    let focus = std::env::var_os("CARGO_FEATURE_TEST_FOCUS").is_some();
    println!("cargo::rustc-check-cfg=cfg(test_focus)");
    if focus {
        println!("cargo::rustc-cfg=test_focus");
    }
    for line in text.lines() {
        let Some((name, _)) = line.split_once('=') else {
            continue;
        };
        let Some(group) = name.trim().strip_prefix("tests-") else {
            continue;
        };
        let cfg = format!("tests_{}", group.replace('-', "_"));
        println!("cargo::rustc-check-cfg=cfg({cfg})");
        let feature = format!("CARGO_FEATURE_{}", cfg.to_uppercase());
        if !focus || std::env::var_os(feature).is_some() {
            println!("cargo::rustc-cfg={cfg}");
        }
    }
}
