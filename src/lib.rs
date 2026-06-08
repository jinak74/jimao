#![cfg_attr(
    test_focus,
    allow(
        dead_code,
        unused_imports,
        reason = "a focused test build compiles only its group's tests"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

pub use jimao_core::{
    assets, headless_scenario, map, net, rules, sim, skirmish_launch, skirmish_modes, util,
};

const _: () = assert!(
    cfg!(feature = "phobos") == rules::PHOBOS_ENABLED,
    "enable Phobos through the jimao package's phobos feature"
);

const _: () = assert!(
    cfg!(feature = "jimx") == rules::JIMX_ENABLED,
    "enable JimX through the jimao package's jimx feature"
);

use jimao_core::rng_continuation;

pub mod asset_tools;

pub mod render;

pub mod ui;

pub mod i18n;

pub mod audio;

pub mod app;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub mod subtitle_preview;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub mod entry;

#[cfg(target_os = "android")]
mod android;

#[cfg(all(test, tests_root))]
mod architecture_guards;

#[cfg(test)]
use jimao_core::test_fixture;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub mod web;

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub mod touch_hud;

#[cfg(all(feature = "wasm", any(test, all(target_arch = "wasm32", target_os = "unknown"))))]
#[path = "web/lifecycle.rs"]
mod browser_lifecycle;

#[cfg(all(feature = "wasm", any(test, all(target_arch = "wasm32", target_os = "unknown"))))]
#[path = "web/ime_protocol.rs"]
mod browser_ime;
