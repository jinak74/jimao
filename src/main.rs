#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use anyhow::Result;
use std::process::ExitCode;

#[cfg(windows)]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> Result<ExitCode> {

    let status = u8::try_from(run()?)?;
    Ok(ExitCode::from(status))
}

fn run() -> Result<i32> {

    #[cfg(not(target_arch = "wasm32"))]
    jimao::sim::parallel::start_worker_pool();

    {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let refs: Vec<_> = args.iter().map(std::ffi::OsString::as_os_str).collect();
        jimao::util::ra2_launch::configure(&refs);
    }
    if let Some(result) =
        jimao::app::frontend::launch::try_replay_verify(std::env::args_os().skip(1))
    {
        return result;
    }
    if let Some(result) =
        jimao::app::frontend::launch::try_game_data_check(std::env::args_os().skip(1))
    {
        return result;
    }
    if let Some(result) =
        jimao::app::frontend::launch::try_language_check(std::env::args_os().skip(1))
    {
        return result;
    }

    if let Some(result) = jimao::app::frontend::launch::try_version(std::env::args_os().skip(1)) {
        return result;
    }

    if let Some(result) = jimao::app::frontend::launch::try_probe(std::env::args_os().skip(1)) {
        return result;
    }

    if let Some(result) =
        jimao::app::frontend::launch::try_generate_map(std::env::args_os().skip(1))
    {
        return result;
    }

    let app_bundle = jimao::app::app_bundle::enter_data_folder();
    let log_path = jimao::entry::init_logging();
    jimao::entry::log_banner(log_path.as_deref());

    jimao::entry::finish(jimao::entry::run(app_bundle))
}
