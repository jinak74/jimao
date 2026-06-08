use std::io::BufRead;

pub fn add_features(
    input: &mut Vec<u8>,
    variables: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut features: Vec<_> = variables
        .into_iter()
        .filter(|name| {
            name.starts_with("CARGO_FEATURE_")
                && !name.starts_with("CARGO_FEATURE_TEST_FOCUS")
                && !name.starts_with("CARGO_FEATURE_TESTS_")
                && !matches!(
                    name.as_str(),
                    "CARGO_FEATURE_WASM_THREADS" | "CARGO_FEATURE_UI_FONTS"
                )
        })
        .collect();
    features.sort();
    for feature in &features {
        input.extend_from_slice(feature.as_bytes());
        input.push(0);
    }
    features
}

pub fn add_source(input: &mut Vec<u8>, path: &str, bytes: &[u8]) {
    input.extend_from_slice(path.replace('\\', "/").as_bytes());
    input.push(0);

    let mut lf = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while !rest.is_empty() {
        rest.read_until(b'\r', &mut lf)
            .expect("reading a byte slice cannot fail");
        if lf.last() == Some(&b'\r') && rest.first() == Some(&b'\n') {
            lf.pop();
        }
    }
    input.extend_from_slice(&(lf.len() as u64).to_le_bytes());
    input.extend_from_slice(&lf);
}

#[test]
fn a_windows_checkout_adds_what_an_lf_checkout_does() {
    let add = |path, bytes: &[u8]| {
        let mut input = Vec::new();
        add_source(&mut input, path, bytes);
        input
    };
    assert_eq!(
        add("src\\main.rs", b"fn main() {}\r\n// a\r\n"),
        add("src/main.rs", b"fn main() {}\n// a\n")
    );
    assert_ne!(add("src/main.rs", b"a\rb\n"), add("src/main.rs", b"ab\n"));
    assert_ne!(add("src/main.rs", b"a\r"), add("src/main.rs", b"a"));
}

#[test]
fn the_thread_pool_and_the_test_groups_add_no_feature() {
    let add = |variables: &[&str]| {
        let mut input = Vec::new();
        add_features(&mut input, variables.iter().map(|name| name.to_string()));
        input
    };
    let desktop = add(&["CARGO_FEATURE_WASM", "CARGO_FEATURE_WASM_NET", "PATH"]);
    assert_eq!(
        add(&[
            "CARGO_FEATURE_WASM_THREADS",
            "CARGO_FEATURE_WASM_NET",
            "CARGO_FEATURE_WASM",
            "CARGO_FEATURE_TESTS_APP",
            "CARGO_FEATURE_TEST_FOCUS",
        ]),
        desktop
    );
    assert_ne!(
        add(&[
            "CARGO_FEATURE_WASM",
            "CARGO_FEATURE_WASM_LAN",
            "CARGO_FEATURE_WASM_NET",
        ]),
        desktop
    );
}

#[test]
fn the_android_librarys_fonts_add_no_feature() {
    let add = |variables: &[&str]| {
        let mut input = Vec::new();
        add_features(&mut input, variables.iter().map(|name| name.to_string()));
        input
    };
    let android = add(&["CARGO_FEATURE_UI_FONTS"]);
    assert_eq!(android, add(&[]));
    assert_ne!(
        add(&["CARGO_FEATURE_UI_FONTS", "CARGO_FEATURE_DEV_OVERLAYS"]),
        android
    );
}
