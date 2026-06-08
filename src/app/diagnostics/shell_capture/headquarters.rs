use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use image::ImageEncoder as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use winit::event_loop::ActiveEventLoop;

use crate::app::AppState;
use crate::app::frontend::headquarters::{self, CaptureAction};
use crate::app::game_data_setup::GameFolderStatus;
use crate::app::shell_route::ShellRoute;
use crate::util::config::GameConfig;

use super::{FRAME_FILE_NAME, PresentedShell, ShellCaptureRequest, write_new_file};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Home,
    Setup,
    SetupResolve,
    Settings,
    SettingsWrite,
    JolLan,
    Skirmish,
    Campaign,
    Saves,
    Media,
}

impl Target {
    pub(super) const ALL: [Self; 10] = [
        Self::Home,
        Self::Setup,
        Self::SetupResolve,
        Self::Settings,
        Self::SettingsWrite,
        Self::JolLan,
        Self::Skirmish,
        Self::Campaign,
        Self::Saves,
        Self::Media,
    ];

    pub(super) fn checkpoint(self) -> &'static str {
        match self {
            Self::Home => "headquarters-home",
            Self::Setup => "headquarters-setup",
            Self::SetupResolve => "headquarters-setup-resolve",
            Self::Settings => "headquarters-settings",
            Self::SettingsWrite => "headquarters-settings-write",
            Self::JolLan => "headquarters-jol-lan",
            Self::Skirmish => "headquarters-skirmish",
            Self::Campaign => "headquarters-campaign",
            Self::Saves => "headquarters-saves",
            Self::Media => "headquarters-media",
        }
    }

    fn action(self) -> Option<CaptureAction> {
        match self {
            Self::Home | Self::Setup | Self::SetupResolve => None,
            Self::Settings | Self::SettingsWrite => Some(CaptureAction::Settings),
            Self::JolLan => Some(CaptureAction::Multiplayer),
            Self::Skirmish => Some(CaptureAction::Skirmish),
            Self::Campaign => Some(CaptureAction::Campaign),
            Self::Saves => Some(CaptureAction::Saves),
            Self::Media => Some(CaptureAction::Movies),
        }
    }

    fn page(self) -> &'static str {
        match self {
            Self::Home | Self::SetupResolve => "home",
            Self::Setup => "assets",
            Self::Settings | Self::SettingsWrite => "settings",
            Self::JolLan => "multiplayer",
            Self::Skirmish => "skirmish",
            Self::Campaign => "campaign",
            Self::Saves => "saves",
            Self::Media => "media",
        }
    }
}

enum Phase {
    Waiting,
    HomeRendered,
    Navigated,
    SettingsRendered,
    JolRendered,
    JolOpen,
    SettingsChanged { previous_vsync: bool },
    SetupRendered { index: usize, folder: PathBuf },
    Selecting { folder: PathBuf },
    Restarted(SetupRestart),
}

#[derive(Serialize, Deserialize)]
struct SetupRestart {
    folder: PathBuf,
    launcher_pid: u32,
}

fn restart_receipt_path(request: &ShellCaptureRequest) -> PathBuf {
    let mut path = request.output_dir().as_os_str().to_os_string();
    path.push(".setup-restart.json");
    path.into()
}

pub(super) struct Capture {
    target: Target,
    phase: Phase,
    evidence: Option<Value>,
}

impl Capture {
    pub(super) fn new(target: Target) -> Self {
        Self {
            target,
            phase: Phase::Waiting,
            evidence: None,
        }
    }

    pub(super) fn prepare_frame(
        &mut self,
        state: &mut AppState,
        event_loop: &ActiveEventLoop,
        request: &ShellCaptureRequest,
    ) -> Result<()> {
        ensure!(
            state.renderer.headquarters_art.is_some(),
            "native headquarters art failed to load"
        );
        if self.target == Target::SetupResolve && matches!(self.phase, Phase::Waiting) {
            let receipt_path = restart_receipt_path(request);
            match std::fs::read(&receipt_path) {
                Ok(bytes) => {
                    let receipt: SetupRestart = serde_json::from_slice(&bytes)
                        .with_context(|| format!("read {}", receipt_path.display()))?;
                    ensure!(
                        std::process::id() != receipt.launcher_pid,
                        "asset setup did not enter a new process"
                    );
                    let loaded = state
                        .platform
                        .game_config
                        .as_ref()
                        .context("restarted client did not load config")?;
                    ensure!(
                        loaded.paths.ra2_dir == receipt.folder,
                        "restarted client loaded {} instead of the selected folder {}",
                        loaded.paths.ra2_dir.display(),
                        receipt.folder.display()
                    );
                    self.phase = Phase::Restarted(receipt);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let awaiting_setup = matches!(self.target, Target::Setup | Target::SetupResolve)
            && !matches!(self.phase, Phase::Restarted(_));
        if awaiting_setup {
            ensure!(
                state.frontend.game_data_setup.needs_setup(),
                "{} requires an unconfigured or unavailable retail directory",
                self.target.checkpoint()
            );
            if let Some(error) = state.frontend.game_data_setup.error() {
                bail!("first-run asset selection failed: {error}");
            }
            if let Some((folder, issues)) = state.frontend.game_data_setup.inspection_report()
                && matches!(self.phase, Phase::Selecting { folder: ref selected } if selected == folder)
                && !issues.is_empty()
            {
                bail!(
                    "selected game folder failed validation: {}",
                    issues.join(" · ")
                );
            }
        } else if let Some(error) = state.frontend.main_menu_shell_error.as_ref() {
            bail!("headquarters requires working retail data for this checkpoint: {error}");
        }
        match &self.phase {
            Phase::HomeRendered => {
                if let Some(action) = self.target.action() {
                    headquarters::capture_activate(state, event_loop, action)?;
                    self.phase = Phase::Navigated;
                }
            }
            Phase::JolRendered => {
                headquarters::capture_activate(state, event_loop, CaptureAction::Lan)?;
                self.phase = Phase::JolOpen;
            }
            Phase::SettingsRendered => {
                let previous_vsync = state.persistence.options_profile.vsync;
                headquarters::capture_activate(state, event_loop, CaptureAction::ToggleVsync)?;
                headquarters::capture_activate(state, event_loop, CaptureAction::LanguageKorean)?;
                let profile = &state.persistence.options_profile;
                ensure!(profile.vsync != previous_vsync, "VSync did not change");
                let expected_mode = if profile.vsync {
                    wgpu::PresentMode::Fifo
                } else {
                    wgpu::PresentMode::AutoNoVsync
                };
                ensure!(
                    state.renderer.gpu.config.present_mode == expected_mode,
                    "the GPU did not apply VSync"
                );
                ensure!(
                    profile.language.as_deref() == Some("ko")
                        && crate::i18n::selected_language() == "ko",
                    "the interface did not apply Korean"
                );
                self.phase = Phase::SettingsChanged { previous_vsync };
            }
            Phase::SetupRendered { index, folder } => {
                let (index, folder) = (*index, folder.clone());
                headquarters::capture_activate(
                    state,
                    event_loop,
                    CaptureAction::SelectAsset(index),
                )?;
                self.phase = Phase::Selecting { folder };
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn record_restart(&self, request: &ShellCaptureRequest) -> Result<bool> {
        if self.target != Target::SetupResolve {
            return Ok(false);
        }
        let Phase::Selecting { folder } = &self.phase else {
            bail!("the game requested an asset restart before the selection was exercised");
        };
        let config = GameConfig::load().context("read persisted asset location before restart")?;
        ensure!(
            config.paths.ra2_dir == *folder,
            "selected folder was not persisted: {}",
            folder.display()
        );
        let receipt = SetupRestart {
            folder: folder.clone(),
            launcher_pid: std::process::id(),
        };
        write_new_file(
            &restart_receipt_path(request),
            &serde_json::to_vec_pretty(&receipt)?,
        )?;
        Ok(true)
    }

    pub(super) fn observe(&mut self, state: &AppState, rendered: PresentedShell) -> Result<bool> {
        let page = headquarters::capture_page(state);
        if rendered == PresentedShell::Headquarters
            && page == Some("home")
            && matches!(self.phase, Phase::Waiting)
        {
            self.phase = Phase::HomeRendered;
        }
        if self.target.action().is_some()
            && !matches!(
                self.phase,
                Phase::Navigated | Phase::SettingsChanged { .. } | Phase::JolOpen
            )
        {
            return Ok(false);
        }

        let details = match self.target {
            Target::Home | Target::Settings
                if rendered == PresentedShell::Headquarters && page == Some(self.target.page()) =>
            {
                json!({})
            }
            Target::SettingsWrite
                if rendered == PresentedShell::Headquarters && page == Some("settings") =>
            {
                match self.phase {
                    Phase::Navigated => {
                        self.phase = Phase::SettingsRendered;
                        return Ok(false);
                    }
                    Phase::SettingsChanged { previous_vsync } => {
                        json!({ "previous_vsync": previous_vsync })
                    }
                    _ => return Ok(false),
                }
            }
            Target::Setup | Target::SetupResolve
                if rendered == PresentedShell::Headquarters
                    && page == Some("assets")
                    && matches!(self.phase, Phase::Waiting) =>
            {
                let setup = &state.frontend.game_data_setup;
                if !setup.has_scanned() {
                    return Ok(false);
                }
                if let Some(error) = setup.scan_error() {
                    bail!("first-run discovery failed: {error}");
                }
                let ready: Vec<_> = setup
                    .candidates()
                    .iter()
                    .enumerate()
                    .filter(|(_, candidate)| matches!(candidate.status, GameFolderStatus::Ready))
                    .map(|(index, candidate)| (index, candidate.path.as_path()))
                    .collect();
                let Some(&(index, folder)) = ready.first() else {
                    bail!("first-run discovery found no usable installation");
                };
                if self.target == Target::SetupResolve {
                    self.phase = Phase::SetupRendered {
                        index,
                        folder: folder.to_owned(),
                    };
                    return Ok(false);
                }
                json!({
                    "scan_finished": true,
                    "ready_candidates": ready.iter().map(|(_, folder)| folder).collect::<Vec<_>>(),
                    "total_candidates": setup.candidates().len(),
                })
            }
            Target::SetupResolve
                if rendered == PresentedShell::Headquarters && page == Some("home") =>
            {
                let Phase::Restarted(receipt) = &self.phase else {
                    return Ok(false);
                };
                json!({
                    "persisted_folder": receipt.folder,
                    "loaded_auto_asset": true,
                    "launcher_pid": receipt.launcher_pid,
                    "restarted_pid": std::process::id(),
                })
            }
            Target::JolLan
                if rendered == PresentedShell::Headquarters && page == Some("multiplayer") =>
            {
                match self.phase {
                    Phase::Navigated => {
                        self.phase = Phase::JolRendered;
                        return Ok(false);
                    }
                    Phase::JolOpen => {
                        use crate::app::frontend::state::ShellMessageBoxPurpose;
                        let dialog = state
                            .frontend
                            .shell_message_box
                            .as_ref()
                            .context("JOL LAN did not open a dialog")?;
                        ensure!(
                            matches!(&dialog.purpose, ShellMessageBoxPurpose::JolGui),
                            "JOL LAN opened a notice rather than the room setup"
                        );
                        ensure!(
                            state.frontend.shell_controller.root_in(dialog.shell_box.dialog).is_some(),
                            "JOL LAN window did not build its controls"
                        );
                        json!({ "lan_choices": dialog.shell_box.buttons.len() })
                    }
                    _ => return Ok(false),
                }
            }
            Target::Skirmish
                if rendered == PresentedShell::Skirmish
                    && state.frontend.shell_route == ShellRoute::Skirmish =>
            {
                let catalog = &state.frontend.scenario_catalog;
                ensure!(
                    catalog.first_local_index().is_some(),
                    "skirmish reached its setup page without local maps"
                );
                json!({ "catalog_entries": catalog.records().len() })
            }
            Target::Campaign
                if rendered == PresentedShell::Campaign
                    && state.frontend.shell_route == ShellRoute::Campaign =>
            {
                ensure!(state.frontend.campaign.is_some(), "campaign view was lost");
                let entries = state.process_assets.campaigns().map_or(0, |registry| {
                    registry
                        .iter()
                        .filter(|campaign| campaign.enabled())
                        .count()
                });
                ensure!(
                    entries > 0,
                    "campaign reached its selection page without campaigns"
                );
                json!({ "campaign_entries": entries })
            }
            Target::Saves
                if rendered == PresentedShell::LoadSavedGame
                    && state.frontend.shell_route == ShellRoute::LoadSavedGame =>
            {
                let browser = state
                    .frontend
                    .load_saved_game
                    .as_ref()
                    .context("saved-games browser was lost")?;
                json!({
                    "entries": browser.entries.len(),
                    "selected": browser.selected(),
                    "loadable": browser.entries.iter().filter(|row| row.loadable).count(),
                })
            }
            Target::Media
                if rendered == PresentedShell::MoviesAndCredits
                    && state.frontend.shell_route == ShellRoute::MoviesAndCredits =>
            {
                json!({})
            }
            _ => return Ok(false),
        };
        self.evidence = Some(json!({
            "page": self.target.page(),
            "language": crate::i18n::selected_language(),
            "entered_from_home": matches!(self.phase, Phase::Navigated | Phase::SettingsChanged { .. }),
            "vsync": state.persistence.options_profile.vsync,
            "present_mode": format!("{:?}", state.renderer.gpu.config.present_mode),
            "profile_language": state.persistence.options_profile.language,
            "details": details,
        }));
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        surface_format: wgpu::TextureFormat,
        byte_length: usize,
    ) -> Result<Value> {
        let evidence = self
            .evidence
            .as_ref()
            .context("headquarters frame was not verified")?;
        Ok(json!({
            "schema_version": "jimao.headquarters-capture.v1",
            "checkpoint": request.checkpoint().as_str(),
            "surface": {
                "width": request.width(),
                "height": request.height(),
                "format": format!("{surface_format:?}"),
                "pixel_layout": "BGRA8",
                "row_order": "top-left",
                "bytes_per_pixel": 4,
                "row_stride": request.width() * 4,
            },
            "headquarters": evidence,
            "language_override": request.language.is_some(),
            "frame": {
                "path": FRAME_FILE_NAME,
                "preview": "frame.png",
                "byte_length": byte_length,
            },
        }))
    }
}

pub(super) fn png(request: &ShellCaptureRequest, pixels: &[u8]) -> Result<Vec<u8>> {
    let mut rgba = pixels.to_vec();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let mut encoded = Vec::new();
    image::codecs::png::PngEncoder::new(&mut encoded).write_image(
        &rgba,
        request.width(),
        request.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(encoded)
}
