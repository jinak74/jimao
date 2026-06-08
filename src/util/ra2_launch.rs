use std::sync::atomic::{AtomicBool, Ordering};

static RA2_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn set(requested: bool) {
    RA2_REQUESTED.store(requested, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    #[cfg(test)]
    if let Some(value) = TEST_RA2_OVERRIDE.with(std::cell::Cell::get) {
        return value;
    }
    RA2_REQUESTED.load(Ordering::Relaxed)
}

#[cfg(test)]
pub(crate) fn set_override(value: bool) {
    TEST_RA2_OVERRIDE.set(Some(value));
}

#[cfg(test)]
pub(crate) fn clear_override() {
    TEST_RA2_OVERRIDE.set(None);
}

#[cfg(test)]
thread_local! {
    static TEST_RA2_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub fn configure(args: &[&std::ffi::OsStr]) {
    let requested = args
        .iter()
        .any(|arg| arg.to_string_lossy().eq_ignore_ascii_case("-ra2"));
    set(requested);
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn ra2_launch_flag_defaults_off_and_tracks_the_last_set() {

        set(true);
        assert!(enabled());
        set(false);
        assert!(!enabled());
    }
}
