use std::sync::OnceLock;

pub struct Hooks {

    pub start: fn() -> bool,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn start() -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.start)())
}
