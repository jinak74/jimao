use std::sync::OnceLock;

pub struct Hooks {

    pub export: fn(folder: &str, done: &str, failed: &str) -> bool,

    pub export_zip: fn(folder: &str, done: &str, failed: &str, progress: &str) -> bool,

    pub pin: fn(folder: &str, id: &str) -> bool,

    pub pick_zip: fn(failed: &str) -> bool,

    pub pick_folder: fn(failed: &str) -> bool,

    pub forget: fn(folder: &str, id: &str) -> bool,

    pub take_picked: fn() -> Option<String>,

    pub clear_picked: fn(),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn available() -> bool {
    HOOKS.get().is_some()
}

pub fn export(folder: &str, done: &str, failed: &str) -> bool {
    HOOKS
        .get()
        .is_some_and(|hooks| (hooks.export)(folder, done, failed))
}

pub fn export_zip(folder: &str, done: &str, failed: &str, progress: &str) -> bool {
    HOOKS
        .get()
        .is_some_and(|hooks| (hooks.export_zip)(folder, done, failed, progress))
}

pub fn pick_zip(failed: &str) -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.pick_zip)(failed))
}

pub fn pick_folder(failed: &str) -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.pick_folder)(failed))
}

pub fn take_picked() -> Option<std::path::PathBuf> {
    HOOKS
        .get()
        .and_then(|hooks| (hooks.take_picked)())
        .map(std::path::PathBuf::from)
}

pub fn clear_picked() {
    if let Some(hooks) = HOOKS.get() {
        (hooks.clear_picked)();
    }
}

pub fn forget(folder: &str, id: &str) -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.forget)(folder, id))
}

pub fn pin(folder: &str, id: &str) -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.pin)(folder, id))
}
