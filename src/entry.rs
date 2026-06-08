#[cfg(target_os = "android")]
use anyhow::Context;
use anyhow::Result;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use winit::event_loop::EventLoop;

use crate::app::frontend::launch::{AppLaunchMode, parse_launch_args};

pub fn init_logging() -> Option<PathBuf> {

    let name = if crate::app::map_picture::is_invocation(std::env::args_os().skip(1)) {
        "map-picture"
    } else {
        "ra2"
    };
    let log_path = match crate::util::logging::init_file_logger(name) {
        Ok(path) => {
            eprintln!("Logging to {}", path.display());
            Some(path)
        }
        Err(err) => {
            eprintln!("Failed to initialize file logger: {err}");
            let _ = crate::util::logging::init_stderr_logger("info");
            None
        }
    };

    crate::util::logging::install_panic_hook(
        log_path.as_deref(),
        Some(crate::app::system_dialog::report_panic),
    );

    log_path
}

pub fn log_banner(log_path: Option<&Path>) {
    log::info!(
        "JIMAO {} starting ({}/{})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );

    log::info!(
        "Multiplayer build: {}",
        crate::app::shell_network_setup::agreement::version()
    );
    log::info!(
        "Phobos support compiled in: {}",
        crate::rules::PHOBOS_ENABLED
    );
    log::info!("NPatch support: in every build, from the game's data");
    log::info!("JimX support compiled in: {}", crate::rules::JIMX_ENABLED);
    if let Some(path) = log_path {
        log::info!("Log file: {}", path.display());
    }
}

#[cfg(target_os = "android")]
pub fn adopt_android_data_dir(dir: &Path) -> Result<()> {
    crate::util::platform_dir::set(dir.to_path_buf());
    std::fs::create_dir_all(dir)
        .with_context(|| format!("create the Android data directory {}", dir.display()))?;
    std::env::set_current_dir(dir)
        .with_context(|| format!("enter the Android data directory {}", dir.display()))?;
    Ok(())
}

pub fn run(app_bundle: bool) -> Result<i32> {
    run_with_args(app_bundle, std::env::args_os().skip(1))
}

fn run_with_args(app_bundle: bool, args: impl IntoIterator<Item = OsString>) -> Result<i32> {
    let (mod_switch, args) = crate::app::mods::take_switch(args.into_iter().collect())?;
    let launch_mode = parse_launch_args(args)?;

    if let AppLaunchMode::Exit(exit) = launch_mode {
        return Ok(print_exit(exit));
    }

    let _wall_clock_period = crate::app::match_runtime::frame_pacer::WallClockPeriod::hold();

    let mut builder = EventLoop::builder();

    #[cfg(target_os = "macos")]
    if matches!(&launch_mode, AppLaunchMode::MapPicture(_))
        || matches!(&launch_mode, AppLaunchMode::Spawn(_))
            && crate::app::App::spawn_hidden_window_requested()
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Prohibited);
    }
    let event_loop: EventLoop<()> = builder.build()?;

    run_with(launch_mode, app_bundle, event_loop, mod_switch)
}

fn print_exit(exit: crate::app::frontend::startup_options::StartupExit) -> i32 {
    let text = crate::app::frontend::startup_options::exit_text(exit);
    if exit == crate::app::frontend::startup_options::StartupExit::InvalidSwitch {
        log::warn!(
            "Invalid option switch: an -X switch had something other than Q after it, so the game did not start."
        );
    }
    println!("{text}");
    1
}

pub fn run_with_loop(
    launch_mode: AppLaunchMode,
    app_bundle: bool,
    event_loop: EventLoop<()>,
) -> Result<i32> {
    run_with(launch_mode, app_bundle, event_loop, None)
}

pub fn run_with_loop_and_entry(
    launch_mode: AppLaunchMode,
    app_bundle: bool,
    event_loop: EventLoop<()>,
    entry: Option<&str>,
) -> Result<i32> {
    let mod_switch = entry.and_then(crate::app::mods::launch_entry_switch);
    run_with(launch_mode, app_bundle, event_loop, mod_switch)
}

fn run_with(
    launch_mode: AppLaunchMode,
    app_bundle: bool,
    event_loop: EventLoop<()>,
    mut mod_switch: Option<crate::app::mods::ModSwitch>,
) -> Result<i32> {

    #[cfg(not(target_arch = "wasm32"))]
    crate::sim::parallel::start_worker_pool();

    if matches!(launch_mode, AppLaunchMode::Interactive(_)) {
        crate::app::system_dialog::enable_fatal_messages();

        crate::i18n::init(None, None);
    }

    if let AppLaunchMode::Exit(exit) = launch_mode {
        return Ok(print_exit(exit));
    }

    let _instance_guard = match &launch_mode {
        AppLaunchMode::Interactive(_) | AppLaunchMode::Spawn(_) | AppLaunchMode::Replay(_) => {
            match crate::util::single_instance::acquire(crate::app::WINDOW_TITLE) {
                crate::util::single_instance::SingleInstance::Acquired(guard) => Some(guard),
                crate::util::single_instance::SingleInstance::AlreadyRunning => {
                    if matches!(
                        &launch_mode,
                        AppLaunchMode::Spawn(_) | AppLaunchMode::Replay(_)
                    ) {
                        anyhow::bail!(
                            "cannot start an external session or replay while another JIMAO instance is running"
                        );
                    }

                    log::info!("JIMAO is already running — raised the existing window");
                    return Ok(0);
                }
            }
        }
        _ => None,
    };

    let mut app: crate::app::App = match launch_mode {
        AppLaunchMode::Exit(_) => {
            unreachable!("a startup exit returned above")
        }
        AppLaunchMode::Interactive(options) => {

            log::info!("Retail startup switches: {options:?}");
            let mut app = crate::app::App::new(options);
            if app_bundle {
                app.ask_for_game_folder_first();
            }
            app
        }
        AppLaunchMode::Spawn(options) => crate::app::App::new_spawn(options)?,
        AppLaunchMode::Replay(request) => crate::app::App::new_replay(request),

        AppLaunchMode::MapPicture(mut request) => {
            mod_switch = request.take_mod_switch(mod_switch.take())?;
            crate::app::map_picture::watch_lifetime();
            crate::app::App::new_map_picture(request)
        }
        AppLaunchMode::ShellCapture(request) => {
            request.validate_runtime_environment()?;
            crate::app::App::new_shell_capture(request)
        }
        AppLaunchMode::TacticalCapture(request) => {
            request.validate_runtime_environment()?;
            crate::app::App::new_tactical_capture(request)
        }
    };
    app.set_mod_switch(mod_switch);
    app.set_sim_wake(event_loop.create_proxy());

    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        event_loop.run_app(&mut app)
    }));
    match ran {
        Ok(result) => result?,
        Err(panic) => {
            app.save_replay_after_panic();

            crate::app::system_dialog::report_reraised_panic(&*panic);
            std::panic::resume_unwind(panic);
        }
    }

    let spawn_status = app.finish_spawn_launch();
    app.finish_capture()?;

    log::info!("JIMAO shut down cleanly");
    Ok(spawn_status.unwrap_or(0))
}

pub fn finish(result: Result<i32>) -> Result<i32> {
    if let Err(error) = &result {
        log::error!("JIMAO exited with an error: {error:#}");
    }
    log::logger().flush();
    let status = result?;
    if status == 0 {
        crate::app::restart::start_again_if_asked();
    }

    Ok(status)
}

#[cfg(all(test, tests_root))]
mod tests {
    use super::run_with_args;
    use std::ffi::OsString;

    #[test]
    fn native_help_exits_without_initializing_an_event_loop() {

        assert_eq!(run_with_args(false, [OsString::from("-h")]).unwrap(), 1);

        assert_eq!(run_with_args(false, [OsString::from("-XA")]).unwrap(), 1);
    }
}
