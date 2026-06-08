use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::util::file_system;

const RECORD: &str = "GraphicsLostAtStart.txt";
const RECORD_HEADER: &str = "# JIMAO lost its graphics device, or never finished starting, on these\n\
                             # graphics APIs, so it starts on the other one. Delete this file to try them\n\
                             # again; WGPU_BACKEND=vulkan or dx12 overrides it for one start.\n";

const STARTING: &str = "GraphicsStarting.txt";
const UNFINISHED: &str = "(never finished starting)";

const WINDOWS_APIS: [wgpu::Backend; 2] = [wgpu::Backend::Vulkan, wgpu::Backend::Dx12];

static SETTINGS_DIR: OnceLock<PathBuf> = OnceLock::new();

static STARTED: AtomicBool = AtomicBool::new(false);

static FORCED: OnceLock<wgpu::Backend> = OnceLock::new();

pub(crate) fn backends(
    settings_dir: Option<&Path>,
    forced: Option<wgpu::Backend>,
) -> wgpu::Backends {
    if let Some(api) = forced {
        let _ = FORCED.set(api);
    }
    let Some(dir) = settings_dir else {
        return forced.map_or(wgpu::Backends::PRIMARY, wgpu::Backends::from);
    };
    let _ = SETTINGS_DIR.set(dir.to_owned());
    if let Some(api) = forced {

        let _ = note_unfinished_in(dir);
        log::info!("JIM.INI asks for {} ([JIM] GraphicsAPI=)", api_name(api));
        return wgpu::Backends::from(api);
    }
    if !cfg!(target_os = "windows") {
        return wgpu::Backends::PRIMARY;
    }
    recorded_in(dir)
}

pub(crate) fn after_failure(asked: wgpu::Backends) -> Option<wgpu::Backends> {

    forget_start();
    after_failure_of(asked, FORCED.get().copied(), || match SETTINGS_DIR.get() {
        Some(dir) if cfg!(target_os = "windows") => recorded_in(dir),
        _ => wgpu::Backends::PRIMARY,
    })
}

fn after_failure_of(
    asked: wgpu::Backends,
    forced: Option<wgpu::Backend>,
    recorded: impl FnOnce() -> wgpu::Backends,
) -> Option<wgpu::Backends> {
    if asked == wgpu::Backends::PRIMARY {
        return None;
    }
    if forced.map(wgpu::Backends::from) == Some(asked) {
        let recorded = recorded();

        if recorded != asked {
            return Some(recorded);
        }
    }
    Some(wgpu::Backends::PRIMARY)
}

fn recorded_in(dir: &Path) -> wgpu::Backends {
    if let Some(api) = note_unfinished_in(dir) {
        log::warn!(
            "The last start never finished on {}: the driver hung or the game was closed before its first menu",
            api_name(api)
        );
    }
    let failed = read_failed(dir);
    match other_api(&failed) {
        Some(api) => {
            log::warn!(
                "An earlier start failed on {}; this one draws through {} ({} says so; delete it to try again)",
                failed
                    .iter()
                    .map(|api| api_name(*api))
                    .collect::<Vec<_>>()
                    .join(" and "),
                api_name(api),
                dir.join(RECORD).display()
            );
            wgpu::Backends::from(api)
        }
        None => wgpu::Backends::PRIMARY,
    }
}

pub(crate) fn starting(info: &wgpu::AdapterInfo) {
    if !cfg!(target_os = "windows") {
        return;
    }
    if let Some(dir) = SETTINGS_DIR.get() {
        starting_in(dir, info.backend, &adapter_line(info));
    }
}

pub(crate) fn forget_start() {
    if let Some(dir) = SETTINGS_DIR.get() {
        forget_start_in(dir);
    }
}

pub(crate) fn start_finished() {
    STARTED.store(true, Ordering::Release);
    if let (Some(dir), Some(identity)) = (SETTINGS_DIR.get(), crate::render::gpu::device_identity())
    {
        forget_start_in(dir);
        finish_in(dir, identity.backend);
    }
}

pub(crate) fn record_loss() -> Option<wgpu::Backend> {
    if STARTED.load(Ordering::Acquire) || !cfg!(target_os = "windows") {
        return None;
    }
    let dir = SETTINGS_DIR.get()?;
    let identity = crate::render::gpu::device_identity()?;

    forget_start_in(dir);
    record_loss_in(
        dir,
        identity.backend,
        &format!(
            "{:04x}:{:04x} {}",
            identity.vendor, identity.device, identity.name
        ),
        FORCED.get().is_some(),
    )
}

fn adapter_line(info: &wgpu::AdapterInfo) -> String {
    format!("{:04x}:{:04x} {}", info.vendor, info.device, info.name)
}

fn starting_in(dir: &Path, api: wgpu::Backend, adapter: &str) {
    let path = dir.join(STARTING);
    if let Err(error) = file_system::write(&path, format!("{} {adapter}\n", api.to_str())) {

        log::warn!("Could not write {}: {error}", path.display());
    }
}

fn forget_start_in(dir: &Path) {
    let path = dir.join(STARTING);
    match file_system::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => log::warn!("Could not remove {}: {error}", path.display()),
    }
}

fn note_unfinished_in(dir: &Path) -> Option<wgpu::Backend> {
    let line = file_system::read_to_string(dir.join(STARTING)).ok()?;
    forget_start_in(dir);
    let line = line.trim();
    let api = api_of(line)?;
    let mut lines = read_lines(dir);
    if !lines.iter().any(|known| api_of(known) == Some(api)) {
        lines.push(format!("{line} {UNFINISHED}"));
        write_lines(dir, &lines);
    }
    Some(api)
}

pub(crate) fn api_name(api: wgpu::Backend) -> &'static str {
    match api {
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Dx12 => "DirectX 12",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::Metal => "Metal",
        other => other.to_str(),
    }
}

fn other_api(failed: &[wgpu::Backend]) -> Option<wgpu::Backend> {
    if failed.is_empty() {
        return None;
    }
    WINDOWS_APIS
        .iter()
        .copied()
        .find(|api| !failed.contains(api))
}

fn record_loss_in(
    dir: &Path,
    api: wgpu::Backend,
    adapter: &str,
    forced: bool,
) -> Option<wgpu::Backend> {

    if !WINDOWS_APIS.contains(&api) {
        return None;
    }
    let mut lines = read_lines(dir);
    if !lines.iter().any(|line| api_of(line) == Some(api)) {
        lines.push(format!("{} {adapter}", api.to_str()));
        write_lines(dir, &lines);
    }
    if forced {
        return None;
    }
    let failed: Vec<wgpu::Backend> = lines.iter().filter_map(|line| api_of(line)).collect();
    other_api(&failed)
}

fn finish_in(dir: &Path, api: wgpu::Backend) {
    let lines = read_lines(dir);
    let kept: Vec<String> = lines
        .iter()
        .filter(|line| api_of(line) != Some(api))
        .cloned()
        .collect();
    if kept.len() != lines.len() {
        log::info!(
            "Startup finished on {}: it leaves {}",
            api_name(api),
            dir.join(RECORD).display()
        );
        write_lines(dir, &kept);
    }
}

fn read_failed(dir: &Path) -> Vec<wgpu::Backend> {
    read_lines(dir)
        .iter()
        .filter_map(|line| api_of(line))
        .collect()
}

fn read_lines(dir: &Path) -> Vec<String> {
    file_system::read_to_string(dir.join(RECORD))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

fn write_lines(dir: &Path, lines: &[String]) {
    let path = dir.join(RECORD);
    let result = if lines.is_empty() {
        match file_system::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    } else {
        file_system::write(&path, format!("{RECORD_HEADER}{}\n", lines.join("\n")))
    };
    if let Err(error) = result {

        log::warn!("Could not write {}: {error}", path.display());
    }
}

fn api_of(line: &str) -> Option<wgpu::Backend> {
    match line.split_whitespace().next()? {
        "vulkan" => Some(wgpu::Backend::Vulkan),
        "dx12" => Some(wgpu::Backend::Dx12),
        _ => None,
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use wgpu::Backend::{Dx12, Gl, Vulkan};

    fn record_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jim-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_start_lost_on_vulkan_sends_the_next_one_to_directx12() {
        let dir = record_dir("startup-backend-loss");
        assert_eq!(other_api(&[]), None);
        assert_eq!(
            record_loss_in(&dir, Vulkan, "10de:139a GeForce GTX 950M", false),
            Some(Dx12)
        );
        assert_eq!(read_failed(&dir), [Vulkan]);

        assert_eq!(
            record_loss_in(&dir, Vulkan, "10de:139a GeForce GTX 950M", false),
            Some(Dx12)
        );
        assert_eq!(read_lines(&dir).len(), 1);
        let text = std::fs::read_to_string(dir.join(RECORD)).unwrap();
        assert!(text.starts_with("# JIMAO"), "{text}");
        assert!(
            text.contains("\nvulkan 10de:139a GeForce GTX 950M\n"),
            "{text}"
        );

        assert_eq!(
            record_loss_in(&dir, Dx12, "10de:139a NVIDIA GeForce GTX 950M", false),
            None
        );
        assert_eq!(read_failed(&dir), [Vulkan, Dx12]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_start_that_never_finished_fails_its_api() {
        let dir = record_dir("startup-backend-unfinished");

        starting_in(&dir, Vulkan, "8086:5916 Intel(R) HD Graphics 620");
        forget_start_in(&dir);
        assert_eq!(note_unfinished_in(&dir), None);
        assert_eq!(read_failed(&dir), []);

        starting_in(&dir, Vulkan, "8086:5916 Intel(R) HD Graphics 620");
        assert_eq!(note_unfinished_in(&dir), Some(Vulkan));
        assert!(!dir.join(STARTING).exists());
        assert_eq!(read_failed(&dir), [Vulkan]);
        assert_eq!(other_api(&read_failed(&dir)), Some(Dx12));
        let text = std::fs::read_to_string(dir.join(RECORD)).unwrap();
        assert!(
            text.contains(
                "\nvulkan 8086:5916 Intel(R) HD Graphics 620 (never finished starting)\n"
            ),
            "{text}"
        );

        assert_eq!(note_unfinished_in(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_start_that_finishes_takes_its_api_out_of_the_record() {
        let dir = record_dir("startup-backend-finish");
        record_loss_in(&dir, Vulkan, "10de:139a GeForce GTX 950M", false);
        record_loss_in(&dir, Dx12, "10de:139a NVIDIA GeForce GTX 950M", false);
        finish_in(&dir, Dx12);
        assert_eq!(read_failed(&dir), [Vulkan]);

        finish_in(&dir, Dx12);
        assert_eq!(read_failed(&dir), [Vulkan]);

        finish_in(&dir, Vulkan);
        assert!(!dir.join(RECORD).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_api_from_jim_ini_that_cannot_start_leaves_the_records_choice() {
        use wgpu::Backends;
        let dir = record_dir("startup-backend-forced-failure");

        starting_in(&dir, Vulkan, "8086:5916 Intel(R) HD Graphics 620");
        let after = |asked, forced| after_failure_of(asked, forced, || recorded_in(&dir));
        assert_eq!(after(Backends::GL, Some(Gl)), Some(Backends::DX12));

        assert_eq!(after(Backends::DX12, Some(Gl)), Some(Backends::PRIMARY));
        assert_eq!(after(Backends::PRIMARY, Some(Gl)), None);

        assert_eq!(after(Backends::DX12, Some(Dx12)), Some(Backends::PRIMARY));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_loss_on_the_api_jim_ini_names_promises_no_other() {
        let dir = record_dir("startup-backend-forced-loss");
        let intel = "8086:5916 Intel(R) HD Graphics 620";
        assert_eq!(record_loss_in(&dir, Vulkan, intel, false), Some(Dx12));

        assert_eq!(record_loss_in(&dir, Gl, intel, true), None);
        assert_eq!(read_lines(&dir).len(), 1);

        assert_eq!(record_loss_in(&dir, Dx12, intel, true), None);
        assert_eq!(read_failed(&dir), [Vulkan, Dx12]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
