const PRODUCT_NAME: &str = "Phobos";

const VERSION_MAJOR: u32 = 0;

const VERSION_MINOR: u32 = 5;

const VERSION_REVISION: u32 = 0;

const VERSION_PATCH: u32 = 0;

const PRERELEASE_SUFFIX: Option<&str> = Some("alpha1");

const VERSION_PREFIX: &str = "v";

const NIGHTLY: bool = false;

pub(crate) const SHOWS_DESCRIPTION: bool = PRERELEASE_SUFFIX.is_some() || NIGHTLY;

fn version_long() -> String {
    format!("{VERSION_MAJOR}.{VERSION_MINOR}.{VERSION_REVISION}.{VERSION_PATCH}")
}

pub(crate) fn product_version() -> String {
    let numeric = version_long();
    match (PRERELEASE_SUFFIX, NIGHTLY) {
        (Some(suffix), false) => format!("{VERSION_PREFIX}{numeric}-{suffix}"),
        _ => format!("{VERSION_PREFIX}{numeric}"),
    }
}

pub(crate) fn version_description() -> String {
    let text = format!("{PRODUCT_NAME} {}", product_version());
    if NIGHTLY {
        format!("{text}. DO NOT SHIP IN MODS!")
    } else if SHOWS_DESCRIPTION {
        format!("{text}. Please test the build before shipping.")
    } else {
        text
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn version_is_the_four_part_native_number() {
        assert_eq!(version_long(), "0.5.0.0");
    }

    #[test]
    fn a_pre_release_carries_its_suffix_and_a_stable_version_does_not() {
        assert_eq!(product_version(), "v0.5.0.0-alpha1");
    }

    #[test]
    fn the_description_matches_the_native_testing_build_text() {
        assert_eq!(
            version_description(),
            "Phobos v0.5.0.0-alpha1. Please test the build before shipping.",
            "src/Phobos.cpp TESTING_BUILD arm"
        );
    }

    #[test]
    fn the_testing_build_shows_the_description() {
        assert!(SHOWS_DESCRIPTION);
    }
}
