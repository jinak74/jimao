use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use anyhow::{Context, Result, ensure};

use crate::app::AppState;
use crate::app::state::PlatformWindow;
use crate::assets::asset_manager::MediaArchiveMode;
use crate::i18n::{tr, tr_fill};
use crate::util::config::{GameConfig, set_paths_key};

mod discovery;

pub(super) struct GameFolderCandidate {
    pub(super) path: PathBuf,
    pub(super) status: GameFolderStatus,
}

pub(super) enum GameFolderStatus {
    Ready,
    Invalid(Vec<String>),
}

pub(super) struct GameDataSetup {
    media_mode: Option<MediaArchiveMode>,
    needs_setup: bool,
    scan: Option<Scan>,
    scanned: bool,
    scan_cancelled: bool,
    scan_error: Option<String>,
    candidates: Vec<GameFolderCandidate>,
    management_open: bool,
    inspection: Option<Inspection>,
    inspection_report: Option<(PathBuf, Vec<String>)>,
    configured_report: Option<(PathBuf, Vec<String>)>,
    error: Option<String>,
}

struct Scan {
    finished: Receiver<discovery::ScanReport>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

struct Inspection {
    folder: PathBuf,
    finished: Receiver<Vec<String>>,
}

impl GameDataSetup {
    pub(super) fn new(media_mode: Option<MediaArchiveMode>, needs_setup: bool) -> Self {
        Self {
            media_mode,
            needs_setup: media_mode.is_some() && needs_setup,
            scan: None,
            scanned: false,
            scan_cancelled: false,
            scan_error: None,
            candidates: Vec::new(),
            management_open: false,
            inspection: None,
            inspection_report: None,
            configured_report: None,
            error: None,
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.media_mode.is_some()
    }

    pub(super) fn needs_setup(&self) -> bool {
        self.needs_setup
    }

    pub(super) fn is_scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub(super) fn has_scanned(&self) -> bool {
        self.scanned
    }

    pub(super) fn scan_cancelled(&self) -> bool {
        self.scan_cancelled
    }

    pub(super) fn scan_error(&self) -> Option<&str> {
        self.scan_error.as_deref()
    }

    pub(super) fn inspection_report(&self) -> Option<(&Path, &[String])> {
        self.inspection_report
            .as_ref()
            .map(|(path, issues)| (path.as_path(), issues.as_slice()))
    }

    pub(super) fn dismiss_inspection_report(&mut self) -> bool {
        if self.inspection_report.take().is_none() {
            return false;
        }
        self.error = None;
        true
    }

    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(super) fn candidates(&self) -> &[GameFolderCandidate] {
        &self.candidates
    }

    pub(super) fn show_panel(&self) -> bool {
        self.management_open
    }

    pub(super) fn is_validating(&self) -> bool {
        self.inspection.is_some()
    }

    pub(super) fn can_choose(&self) -> bool {
        !self.is_validating()
    }

    pub(super) fn body(&self, configured: Option<&Path>, startup_error: &str) -> String {
        let report = self
            .inspection_report
            .as_ref()
            .or(self.configured_report.as_ref());
        let folder = self
            .inspection
            .as_ref()
            .map(|scan| scan.folder.as_path())
            .or_else(|| report.map(|(folder, _)| folder.as_path()))
            .or(configured);
        let folder = folder.map_or_else(
            || tr("JIM:NoGameInstallation"),
            |path| path.display().to_string(),
        );
        let mut body = tr_fill("JIM:GameFolderSetupText", &[("folder", &folder)]);
        if let Some(error) = self.error().or(self.scan_error()) {
            body.push_str("\n\n");
            body.push_str(&tr_fill("JIM:GameFolderSetupError", &[("error", &error)]));
        }
        if self.is_validating() || self.is_scanning() {
            body.push_str("\n\n");
            body.push_str(&tr("JIM:GameFolderSetupChecking"));
        } else if let Some((_, required)) = report
            && !required.is_empty()
        {
            body.push_str("\n\n");
            body.push_str(&tr("JIM:GameFolderSetupMissing"));
            for issue in required {
                body.push_str("\n• ");
                body.push_str(issue);
            }
        } else if !startup_error.is_empty() {
            body.push_str("\n\n");
            body.push_str(&tr_fill(
                "JIM:StartupDetails",
                &[("details", &startup_error)],
            ));
        }
        body
    }

    fn begin_scan(&mut self, window: &PlatformWindow, configured: Option<PathBuf>) {
        let Some(media_mode) = self.media_mode else {
            return;
        };
        if self.is_scanning() || self.is_validating() {
            return;
        }
        self.candidates.clear();
        self.inspection_report = None;
        self.configured_report = None;
        self.error = None;
        self.scanned = false;
        self.scan_cancelled = false;
        self.scan_error = None;
        let (send, finished) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let window = window.clone();
        match std::thread::Builder::new()
            .name("local-game-discovery".into())
            .spawn(move || {
                let configured_explicitly = GameConfig::path().is_some_and(|path| path.is_file());
                let report = discovery::scan(
                    configured,
                    configured_explicitly,
                    media_mode,
                    &worker_cancelled,
                );
                if send.send(report).is_ok() {
                    window.request_redraw();
                }
            }) {
            Ok(_) => {
                self.scan = Some(Scan {
                    finished,
                    cancelled,
                })
            }
            Err(error) => {
                self.scanned = true;
                self.scan_error = Some(error.to_string());
            }
        }
    }

    fn stop_scan(&mut self) {
        if self.scan.take().is_some() {
            self.scanned = true;
            self.scan_cancelled = true;
        }
    }

    fn collect_scan(&mut self) -> bool {
        let Some(scan) = self.scan.as_ref() else {
            return false;
        };
        match scan.finished.try_recv() {
            Ok(report) => {
                if let Some((folder, issues)) = &report.configured {
                    log::info!(
                        "Local game-data check for {}: {} required items unavailable",
                        folder.display(),
                        issues.len()
                    );
                }
                self.candidates = report.candidates;
                self.configured_report = report.configured;
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                self.scan_error = Some(tr("JIM:GameFolderSetupCheckStopped"));
            }
        }
        self.scan = None;
        self.scanned = true;
        true
    }

    fn inspect(&mut self, window: &PlatformWindow, folder: PathBuf) -> io::Result<()> {
        let Some(media_mode) = self.media_mode else {
            return Ok(());
        };
        self.stop_scan();
        self.scanned = true;
        self.scan_cancelled = false;
        self.scan_error = None;
        self.inspection_report = None;
        self.error = None;
        let (send, finished) = mpsc::channel();
        let check_folder = folder.clone();
        let window = window.clone();
        std::thread::Builder::new()
            .name("local-game-data".into())
            .spawn(move || {
                let required =
                    super::game_data_check::required_install_issues(&check_folder, media_mode);
                if send.send(required).is_ok() {
                    window.request_redraw();
                }
            })?;
        self.inspection = Some(Inspection { folder, finished });
        Ok(())
    }
}

pub(super) fn rescan(state: &mut AppState) {
    let configured = state
        .platform
        .game_config
        .as_ref()
        .map(|config| config.paths.ra2_dir.clone());
    state
        .frontend
        .game_data_setup
        .begin_scan(&state.platform.window, configured);
    state.frontend.status_card.reset_scroll();
    state.platform.window.request_redraw();
}

pub(super) fn cancel_scan(state: &mut AppState) {
    state.frontend.game_data_setup.stop_scan();
    state.platform.window.request_redraw();
}

pub(super) fn open_management(state: &mut AppState) {
    if !state.frontend.game_data_setup.enabled() {
        return;
    }
    state.frontend.game_data_setup.management_open = true;
    rescan(state);
}

pub(super) fn close_management(state: &mut AppState) {
    let setup = &mut state.frontend.game_data_setup;
    setup.management_open = false;
    setup.stop_scan();
    setup.inspection = None;
    state.platform.window.request_redraw();
}

pub(super) fn select_candidate(state: &mut AppState, index: usize) {
    let setup = &state.frontend.game_data_setup;
    let Some(candidate) = setup.candidates().get(index) else {
        return;
    };
    if setup.can_choose() && matches!(candidate.status, GameFolderStatus::Ready) {
        let folder = candidate.path.clone();
        inspect_selection(state, folder);
    }
}

fn inspect_selection(state: &mut AppState, folder: PathBuf) {
    let setup = &mut state.frontend.game_data_setup;
    if let Err(error) = setup.inspect(&state.platform.window, folder) {
        setup.error = Some(error.to_string());
    }
    state.frontend.status_card.reset_scroll();
    state.platform.window.request_redraw();
}

pub(super) fn choose(state: &mut AppState) {
    let setup = &state.frontend.game_data_setup;
    if !setup.enabled() || !setup.can_choose() {
        return;
    }
    crate::app::input::hardware_cursor::give_back_arrow(&mut state.platform);
    crate::app::input::cursor::release_cursor_confinement(&mut state.platform);
    let title = tr("JIM:GameFolderSetupChoose");
    match super::mod_import_picker::pick_game_folder(&state.platform.window, &title) {
        Ok(Some(folder)) => inspect_selection(state, folder),
        Ok(None) => {}
        Err(error) => {
            state.frontend.game_data_setup.error = Some(error.to_string());
            state.platform.window.request_redraw();
        }
    }
}

pub(super) fn poll(state: &mut AppState) -> bool {
    let setup = &mut state.frontend.game_data_setup;
    if !setup.enabled() {
        return false;
    }
    let window = &state.platform.window;
    if setup.needs_setup() && !setup.has_scanned() && !setup.is_scanning() {
        let configured = state
            .platform
            .game_config
            .as_ref()
            .map(|config| config.paths.ra2_dir.clone());
        setup.begin_scan(window, configured);
        window.request_redraw();
    }
    if setup.collect_scan() {
        state.frontend.status_card.reset_scroll();
        window.request_redraw();
    }
    let Some(inspection) = setup.inspection.as_ref() else {
        return false;
    };
    let required = match inspection.finished.try_recv() {
        Ok(required) => required,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => {
            setup.inspection = None;
            setup.error = Some(tr("JIM:GameFolderSetupCheckStopped"));
            window.request_redraw();
            return false;
        }
    };
    let Some(inspection) = setup.inspection.take() else {
        return false;
    };
    log::info!(
        "Local game-data check for {}: {} required items unavailable",
        inspection.folder.display(),
        required.len()
    );
    if required.is_empty() {
        match set_game_folder(&inspection.folder) {
            Ok(()) => {
                super::restart::ask_for_game_folder();
                return true;
            }
            Err(error) => setup.error = Some(format!("{error:#}")),
        }
    } else if let Some(row) = setup
        .candidates
        .iter_mut()
        .find(|row| row.path == inspection.folder)
    {
        row.status = GameFolderStatus::Invalid(required.clone());
    }
    setup.inspection_report = Some((inspection.folder, required));
    state.frontend.status_card.reset_scroll();
    window.request_redraw();
    false
}

fn set_game_folder(folder: &Path) -> Result<()> {
    let folder_text = folder
        .to_str()
        .context("The game folder's path is not valid UTF-8")?;
    let path = GameConfig::path().context("Could not locate config.toml")?;
    GameConfig::load()?.with_retail_directory(folder.to_owned())?;

    let current = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let config = set_paths_key(
        current.as_deref().unwrap_or_default(),
        "ra2_dir",
        folder_text,
    );
    if let Some(current) = current {
        let parent = path.parent().context("Missing config directory")?;
        crate::util::file_system::write_staged(parent, config.as_bytes(), |stage| -> Result<()> {
            ensure!(
                std::fs::read_to_string(&path)? == current,
                "The configuration changed during game-folder setup"
            );
            Ok(std::fs::rename(stage, &path)?)
        })
        .with_context(|| format!("update {}", path.display()))?;
    } else {
        crate::util::file_system::write_new(&path, config.as_bytes())
            .with_context(|| format!("create {}", path.display()))?;
    }
    log::info!(
        "Local game folder {} saved to {}",
        folder.display(),
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_folder_issues_do_not_replace_discovered_candidates() {
        let mut setup = GameDataSetup::new(None, false);
        let (send, finished) = mpsc::channel();
        setup.scan = Some(Scan {
            finished,
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        let configured = PathBuf::from(r"C:\Launcher");
        let discovered = PathBuf::from(r"D:\Steam Library\Game");
        let issues = vec![String::from("Missing ra2md.mix")];
        let result = send.send(discovery::ScanReport {
            candidates: vec![GameFolderCandidate {
                path: discovered.clone(),
                status: GameFolderStatus::Ready,
            }],
            configured: Some((configured.clone(), issues.clone())),
        });
        assert!(result.is_ok());

        assert!(setup.collect_scan());
        assert!(setup.inspection_report().is_none());
        assert!(matches!(setup.candidates(), [candidate]
            if candidate.path == discovered && matches!(candidate.status, GameFolderStatus::Ready)));
        assert_eq!(setup.configured_report, Some((configured, issues)));
    }
}
