use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Insets {
    pub left: i32,
    pub top: i32,
}

pub struct Hooks {

    pub insets: fn() -> Insets,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn frame_offset(render: (u32, u32), window: (u32, u32)) -> (i32, i32) {
    let insets = get();
    let sx = if window.0 > 0 {
        f64::from(render.0) / f64::from(window.0)
    } else {
        1.0
    };
    let sy = if window.1 > 0 {
        f64::from(render.1) / f64::from(window.1)
    } else {
        1.0
    };
    (
        (f64::from(insets.left) * sx).round() as i32,
        (f64::from(insets.top) * sy).round() as i32,
    )
}

pub fn get() -> Insets {
    HOOKS.get().map(|hooks| (hooks.insets)()).unwrap_or_default()
}
