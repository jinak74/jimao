#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only client tests call"
    )
)]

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

pub mod assets;

pub mod rules;

pub mod rng_continuation;

pub mod sim;

pub mod map;

pub mod net;

pub mod util;

pub mod headless_scenario;

pub mod skirmish_launch;
pub mod skirmish_modes;

#[cfg(any(test, feature = "test-support"))]
pub mod test_fixture;
