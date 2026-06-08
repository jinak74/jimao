use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::SystemTime;

#[cfg(not(target_os = "android"))]
use anyhow::{Context, Result};

use super::MapPictureRequest;
use crate::map::preview::DecodedPreview;
use crate::map::skirmish_scenarios::SkirmishScenarioSource;
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};

const RUN_TIMEOUT: Duration = Duration::from_secs(180);
const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[cfg(not(target_os = "android"))]
const EXIT_WAIT: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct MapPictures {

    identities: HashMap<String, Identity>,

    failed: HashSet<String>,

    wanted: Option<MapPictureRequest>,
    #[cfg(not(target_os = "android"))]
    running: Option<Running>,

    #[cfg(target_os = "android")]
    pending: Option<(MapPictureRequest, Instant)>,

    #[cfg(target_os = "android")]
    wanted_since: Option<Instant>,

    folder: Option<PathBuf>,

    mod_args: Vec<std::ffi::OsString>,
}

struct Identity {

    file: Option<(PathBuf, u64, Option<SystemTime>)>,
    sha256: String,
}

#[cfg(not(target_os = "android"))]
struct Running {
    sha256: String,
    child: std::process::Child,
    started: Instant,
}

pub(crate) fn picture_for_map(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    map_index: usize,
) -> Option<DecodedPreview> {
    let folder = match &frontend.map_pictures.folder {
        Some(folder) => folder.clone(),
        None => {
            let paths = &platform.game_config.as_ref()?.paths;
            let mods = &frontend.mods;
            let mod_folder = mods
                .active
                .as_ref()
                .map(|active| paths.mods_dir().join(&active.folder));
            let folder = super::generation_folder(
                &paths.map_pictures_dir(),
                &paths.ra2_dir,
                mod_folder.as_deref(),
            );
            frontend.map_pictures.mod_args = mods.child_args();
            frontend.map_pictures.folder = Some(folder.clone());
            folder
        }
    };
    let record = frontend.scenario_catalog.records().get(map_index)?;
    let (sha256, map) = match &record.source {
        SkirmishScenarioSource::Online(sha256) => (sha256.clone(), None),

        _ if crate::map::rmg::is_seed_selection(&record.file_name) => return None,
        _ => {
            let map = record.file_name.clone();
            (
                map_sha256(platform, frontend, process_assets, &map)?,
                Some(map),
            )
        }
    };
    let output = super::picture_path(&folder, &sha256);
    if let Some(picture) = super::read_png(&output) {
        return Some(picture);
    }
    if let Some(map) = map {
        let mut request = MapPictureRequest::for_menus(map, sha256, output);
        request.prepared_mod = frontend.mods.active.as_ref().and_then(|active| {
            active
                .dir
                .is_prepared()
                .then(|| active.dir.path().to_path_buf())
        });
        want(&mut frontend.map_pictures, request);
    }
    None
}

fn map_sha256(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    map: &str,
) -> Option<String> {
    let key = map.to_ascii_lowercase();
    if let Some(identity) = frontend.map_pictures.identities.get(&key)
        && identity
            .file
            .as_ref()
            .is_none_or(|(path, length, modified)| {
                file_stamp(path).is_some_and(|stamp| stamp == (*length, *modified))
            })
    {
        return Some(identity.sha256.clone());
    }
    let ra2_dir = &platform.game_config.as_ref()?.paths.ra2_dir;
    let source = crate::map::source::map_source_identity(ra2_dir, map, process_assets.manager()?)
        .inspect_err(|error| log::debug!("No map file for {map}'s picture: {error:#}"))
        .ok()?;
    let (_, sha256) = source.physical_identity()?;
    let identity = Identity {
        file: match &source {
            crate::map::source::LoadedMapSource::Loose { path, .. } => {
                let (length, modified) = file_stamp(path)?;
                Some((path.clone(), length, modified))
            }
            _ => None,
        },
        sha256: sha256.to_owned(),
    };
    let sha256 = identity.sha256.clone();
    frontend.map_pictures.identities.insert(key, identity);
    Some(sha256)
}

fn file_stamp(path: &std::path::Path) -> Option<(u64, Option<SystemTime>)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

fn want(pictures: &mut MapPictures, request: MapPictureRequest) {
    if pictures.failed.contains(&request.sha256) {
        return;
    }
    #[cfg(not(target_os = "android"))]
    if pictures
        .running
        .as_ref()
        .is_some_and(|running| running.sha256 == request.sha256)
    {
        return;
    }
    #[cfg(target_os = "android")]
    if pictures
        .pending
        .as_ref()
        .is_some_and(|(pending, _)| pending.sha256 == request.sha256)
    {
        return;
    }
    pictures.wanted = Some(request);
    #[cfg(target_os = "android")]
    {
        pictures.wanted_since = Some(Instant::now());
    }
    #[cfg(not(target_os = "android"))]
    start_wanted(pictures);
}

#[cfg(not(target_os = "android"))]
fn start_wanted(pictures: &mut MapPictures) {
    if pictures.running.is_some() {
        return;
    }
    let Some(request) = pictures.wanted.take() else {
        return;
    };
    match start(&request, &pictures.mod_args) {
        Ok(child) => {
            log::info!("Drawing the picture of {}", request.map);
            pictures.running = Some(Running {
                sha256: request.sha256,
                child,
                started: Instant::now(),
            });
        }
        Err(error) => {
            log::warn!("Could not start the picture of {}: {error:#}", request.map);
            pictures.failed.insert(request.sha256);
        }
    }
}

#[cfg(not(target_os = "android"))]
fn start(
    request: &MapPictureRequest,
    mod_args: &[std::ffi::OsString],
) -> Result<std::process::Child> {
    let executable = std::env::current_exe().context("find JIMAO's executable")?;
    let mut command = std::process::Command::new(executable);
    command
        .args(request.run_args(mod_args, crate::util::ra2_launch::enabled()))

        .env_remove("RA2_QUICKPLAY")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {

        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command.spawn()?)
}

#[cfg(not(target_os = "android"))]
pub(crate) fn poll(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    persistence: &crate::app::persistence::PersistenceState,
) -> Option<Instant> {

    if !persistence.hd_map_previews(platform.capture_choices())
        || frontend.screen != GameScreen::MainMenu
    {
        let pictures = &mut frontend.map_pictures;
        pictures.wanted = None;
        if let Some(running) = pictures.running.take() {
            end(running.child);
        }
        return None;
    }
    let pictures = &mut frontend.map_pictures;
    let running = pictures.running.as_mut()?;
    let (drawn, overdue) = match running.child.try_wait() {
        Ok(Some(status)) => (status.success(), false),
        Ok(None) if running.started.elapsed() < RUN_TIMEOUT => {
            return Some(Instant::now() + POLL_INTERVAL);
        }
        Ok(None) => (false, true),
        Err(error) => {
            log::warn!("Lost the map picture run: {error}");
            (false, false)
        }
    };
    let running = pictures.running.take().expect("checked above");
    if overdue {
        end(running.child);
    }
    if !drawn {
        log::warn!(
            "Could not draw the map picture {} (logs/map-picture.log has why)",
            running.sha256
        );
        pictures.failed.insert(running.sha256);
    }
    start_wanted(pictures);
    let next = pictures
        .running
        .is_some()
        .then(|| Instant::now() + POLL_INTERVAL);
    if drawn
        && frontend
            .skirmish_preview_texture
            .as_ref()
            .is_some_and(|texture| texture.hd_setting && texture.hd_picture.is_none())
    {
        frontend.skirmish_preview_texture = None;
    }
    next
}

#[cfg(not(target_os = "android"))]
fn end(mut child: std::process::Child) {
    let _ = child.kill();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

#[cfg(target_os = "android")]
pub(crate) fn poll_helper(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    persistence: &crate::app::persistence::PersistenceState,
) -> Option<Instant> {
    let wanted = persistence.hd_map_previews(platform.capture_choices())
        && frontend.screen == GameScreen::MainMenu;
    if !wanted {

        let pictures = &mut frontend.map_pictures;
        pictures.wanted = None;
        pictures.pending = None;
        return None;
    }

    if let Some((request, started)) = &frontend.map_pictures.pending {

        let ended = super::helper_done_with_request();
        let drawn = request.output.exists();
        if !drawn && !ended && started.elapsed() < RUN_TIMEOUT {
            return Some(Instant::now() + POLL_INTERVAL);
        }
        let (request, _) = frontend.map_pictures.pending.take()?;
        if drawn {
            log::info!("The helper drew the picture of {}", request.map);
            if frontend
                .skirmish_preview_texture
                .as_ref()
                .is_some_and(|texture| texture.hd_setting && texture.hd_picture.is_none())
            {
                frontend.skirmish_preview_texture = None;
            }
        } else {
            log::warn!(
                "The helper did not draw the map picture {} (logs/map-picture.log has why)",
                request.sha256
            );
            frontend.map_pictures.failed.insert(request.sha256);
        }
        return Some(Instant::now() + POLL_INTERVAL);
    }

    const START_DELAY: Duration = Duration::from_millis(1500);
    if frontend
        .map_pictures
        .wanted_since
        .is_some_and(|since| since.elapsed() < START_DELAY)
    {
        return Some(Instant::now() + POLL_INTERVAL);
    }
    if frontend.map_pictures.wanted.is_none() {
        return None;
    }

    if !super::helper_ended() {
        return Some(Instant::now() + POLL_INTERVAL);
    }
    let request = frontend.map_pictures.wanted.take()?;
    if let Some(parent) = request.output.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match super::start_helper(&request, &frontend.map_pictures.mod_args) {
        Ok(()) => {
            log::info!("Started the picture helper for {}", request.map);
            frontend.map_pictures.pending = Some((request, Instant::now()));
            Some(Instant::now() + POLL_INTERVAL)
        }
        Err(error) => {
            log::warn!("Could not start the picture helper: {error:#}");
            frontend.map_pictures.failed.insert(request.sha256);
            None
        }
    }
}

pub(crate) fn drawing_map(pictures: &MapPictures, file_name: &str) -> bool {
    #[cfg(target_os = "android")]
    {
        let drawn = |request: &MapPictureRequest| request.map.eq_ignore_ascii_case(file_name);
        pictures
            .pending
            .as_ref()
            .is_some_and(|(request, _)| drawn(request))
            || pictures.wanted.as_ref().is_some_and(drawn)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (pictures, file_name);
        false
    }
}

pub(crate) fn stop_for_exit(pictures: &mut MapPictures) {
    pictures.wanted = None;
    #[cfg(target_os = "android")]
    {
        pictures.pending = None;
    }
    #[cfg(not(target_os = "android"))]
    {
        let Some(mut running) = pictures.running.take() else {
            return;
        };
        let _ = running.child.kill();
        let deadline = Instant::now() + EXIT_WAIT;
        while Instant::now() < deadline && matches!(running.child.try_wait(), Ok(None)) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
