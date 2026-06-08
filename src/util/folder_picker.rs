use std::sync::{Mutex, OnceLock};

struct Hooks {
    request: fn() -> bool,
    cancel: fn() -> bool,
}

static HOOK: OnceLock<Hooks> = OnceLock::new();

static PICKED: Mutex<Option<Option<String>>> = Mutex::new(None);

pub fn install(request: fn() -> bool, cancel: fn() -> bool) -> bool {
    HOOK.set(Hooks { request, cancel }).is_ok()
}

pub fn request() -> bool {
    HOOK.get().is_some_and(|hooks| (hooks.request)())
}

pub fn cancel_import() -> bool {
    HOOK.get().is_some_and(|hooks| (hooks.cancel)())
}

pub fn deliver(picked: Option<String>) {
    if let Ok(mut slot) = PICKED.lock() {
        *slot = Some(picked);
    }
}

pub fn take() -> Option<Option<String>> {
    PICKED.lock().ok().and_then(|mut slot| slot.take())
}
