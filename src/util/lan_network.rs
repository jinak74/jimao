use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Hooks {

    pub acquire: fn(),

    pub release: fn(),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

static CHANGED: AtomicBool = AtomicBool::new(false);

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn acquire() {
    if let Some(hooks) = HOOKS.get() {
        (hooks.acquire)();
    }
}

pub fn release() {
    if let Some(hooks) = HOOKS.get() {
        (hooks.release)();
    }
}

pub fn note_changed() {
    CHANGED.store(true, Ordering::Release);
}

pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::AcqRel)
}
