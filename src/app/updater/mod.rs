mod fetch;
mod install;
mod manifest;
pub(crate) mod notes;

use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::frontend::state::ShellMessageBoxPurpose;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::AppState;
use crate::app::web_link::{DOWNLOAD_PAGE, open_in_browser};
use crate::ui::shell::modal::ShellBox;
use crate::util::time::{Duration, Instant};

use fetch::Progress;
use install::Package;
use manifest::{Offer, Release, Version};

const POLL_INTERVAL: Duration = Duration::from_millis(100);

const UNATTENDED: bool = option_env!("JIMAO_UPDATE_UNATTENDED").is_some();

const GITHUB_RELEASES: &str = "";

#[derive(Default)]
pub(crate) struct Updater {
    phase: Phase,

    lobby_outdated: bool,
}

impl Updater {

    fn lobby_outdated(&mut self, check: impl FnOnce() -> Result<Phase, &'static str>) {
        self.lobby_outdated = true;
        if matches!(self.phase, Phase::NotStarted | Phase::Finished)
            && let Ok(phase) = check()
        {
            log::info!("Updater: the lobby says this version is behind; checking for updates");
            self.phase = phase;
        }
    }

    fn found(&mut self, package: Package, offer: Offer, skipped: Option<Version>) {
        self.phase = if skipped == Some(offer.version()) && !self.lobby_outdated {
            log::info!("Updater: JIMAO {} was skipped", offer.version());
            Phase::Finished
        } else {
            Phase::Found { package, offer }
        };
    }
}

#[derive(Default)]
enum Phase {

    #[default]
    NotStarted,
    Checking {
        package: Package,
        result: Receiver<anyhow::Result<Option<Offer>>>,

        asked: bool,
    },

    Found { package: Package, offer: Offer },

    Offered { package: Package, offer: Offer },
    Downloading {
        release: Release,
        progress: Arc<Progress>,
        result: Receiver<anyhow::Result<Command>>,
    },

    Finished,
}

pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    match std::mem::take(&mut state.frontend.updater.phase) {
        Phase::Checking {
            package,
            result,
            asked,
        } => match result.try_recv() {
            Ok(Ok(Some(offer))) => {
                let what = match offer {
                    Offer::Update(_) => "is available",
                    Offer::Manual { .. } => "needs a download by hand",
                    Offer::NewKey { .. } => "is signed by another key",
                };
                log::info!("Updater: JIMAO {} {what}", offer.version());
                if asked {
                    state.frontend.updater.phase = Phase::Offered { package, offer };

                    if state.frontend.shell_message_box.is_some() {
                        App::close_shell_message_box_from_controller(&mut state.frontend);
                    }
                    open_offer(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.persistence.options_profile,
                    );
                    return None;
                }
                let skipped = Version::parse(&state.persistence.options_profile.skipped_update);
                state.frontend.updater.found(package, offer, skipped);
                poll(state)
            }
            Ok(Ok(None)) => {
                log::info!("Updater: no newer release");
                state.frontend.updater.phase = Phase::Finished;
                if asked {
                    let text =
                        crate::i18n::tr_fill("JIM:UpToDate", &[("version", &Version::current())]);
                    show_notice(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.persistence.options_profile,
                        text,
                    );
                }
                None
            }
            Ok(Err(error)) => {
                log::info!("Updater: check failed: {error:#}");
                state.frontend.updater.phase = Phase::Finished;
                if asked {
                    show_notice(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.persistence.options_profile,
                        crate::i18n::tr(CHECK_FAILED),
                    );
                }
                None
            }
            Err(TryRecvError::Empty) => {
                state.frontend.updater.phase = Phase::Checking {
                    package,
                    result,
                    asked,
                };
                Some(Instant::now() + POLL_INTERVAL)
            }
            Err(TryRecvError::Disconnected) => {
                state.frontend.updater.phase = Phase::Finished;
                if asked {
                    show_notice(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.persistence.options_profile,
                        crate::i18n::tr(CHECK_FAILED),
                    );
                }
                None
            }
        },
        Phase::Found {
            package,
            offer: Offer::Update(release),
        } if UNATTENDED => {
            download(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                package,
                release,
            );
            Some(Instant::now() + POLL_INTERVAL)
        }
        Phase::Found { package, offer } => {

            if crate::app::state::main_menu_at_rest(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.persistence,
            ) || crate::app::state::main_menu_not_shown(&state.frontend)
            {
                state.frontend.updater.phase = Phase::Offered { package, offer };
                App::leave_shell_dialog(
                    state,
                    crate::app::frontend::shell_transition::ShellSlideKind::MainMenu,
                    |state| {
                        crate::app::updater::open_offer(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend,
                            &state.process_assets,
                            &state.persistence.options_profile,
                        )
                    },
                );
            } else {
                state.frontend.updater.phase = Phase::Found { package, offer };
            }
            None
        }
        Phase::Downloading {
            release,
            progress,
            result,
        } => match result.try_recv() {
            Ok(Ok(mut finish)) => {
                state.frontend.updater.phase = Phase::Finished;
                restart(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &state.persistence,
                    &release,
                    &mut finish,
                );
                None
            }

            Ok(Err(_)) if progress.cancel.load(Ordering::Relaxed) => {
                state.frontend.updater.phase = Phase::Finished;
                None
            }
            Ok(Err(error)) => {
                log::warn!("Updater: updating to {} failed: {error:#}", release.version);
                state.frontend.updater.phase = Phase::Finished;
                show_failure(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.persistence.options_profile,
                    release.version,
                    &error,
                );
                None
            }
            Err(TryRecvError::Empty) => {
                if let Some(message_box) = state.frontend.shell_message_box.as_mut()
                    && matches!(message_box.purpose, ShellMessageBoxPurpose::UpdateProgress)
                {
                    message_box.shell_box.body = progress_text(
                        release.version,
                        progress.received.load(Ordering::Relaxed),
                        release.size,
                    );
                }
                state.frontend.updater.phase = Phase::Downloading {
                    release,
                    progress,
                    result,
                };
                Some(Instant::now() + POLL_INTERVAL)
            }
            Err(TryRecvError::Disconnected) => {
                state.frontend.updater.phase = Phase::Finished;
                None
            }
        },
        phase => {
            state.frontend.updater.phase = phase;
            notes::poll_scroll(&state.platform, &state.renderer.gpu, &mut state.frontend)
        }
    }
}

fn start(asked: bool) -> Result<Phase, &'static str> {
    if option_env!("JIMAO_COMMIT").is_none_or(str::is_empty) {
        return Err("JIM:UpdateFromSource");
    }
    let Some(config) = fetch::configuration().map_err(|error| {
        log::warn!("Updater: invalid configuration: {error:#}");
        CHECK_FAILED
    })? else {
        return Err("JIM:UpdateFromSource");
    };
    let (Some(platform), Some(package)) = (manifest::platform(), install::package()) else {
        return Err("JIM:UpdateNotInstalled");
    };
    let (sender, result) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("jim-update-check".into())
        .spawn(move || {
            let _ = sender.send(fetch::check(config, Version::current(), platform));
        });
    match spawned {
        Ok(_) => Ok(Phase::Checking {
            package,
            result,
            asked,
        }),
        Err(error) => {
            log::warn!("Updater: cannot start the check: {error}");
            Err(CHECK_FAILED)
        }
    }
}

const CHECK_FAILED: &str = "JIM:UpdateCheckFailed";

pub(crate) fn open_check(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {

    App::destroy_current_shell_dialog(frontend);
    match std::mem::take(&mut frontend.updater.phase) {
        Phase::Found { package, offer } => {
            frontend.updater.phase = Phase::Offered { package, offer };
            open_offer(window, renderer, frontend, process_assets, options_profile);
        }
        Phase::Checking {
            package, result, ..
        } => {

            frontend.updater.phase = Phase::Checking {
                package,
                result,
                asked: true,
            };
            open_checking(window, renderer, frontend, process_assets, options_profile);
        }
        Phase::NotStarted | Phase::Finished => match start(true) {
            Ok(phase) => {
                frontend.updater.phase = phase;
                open_checking(window, renderer, frontend, process_assets, options_profile);
            }
            Err(reason) => {
                frontend.updater.phase = Phase::Finished;
                show_notice(
                    window,
                    renderer,
                    frontend,
                    process_assets,
                    options_profile,
                    crate::i18n::tr(reason),
                );
            }
        },

        phase @ (Phase::Offered { .. } | Phase::Downloading { .. }) => {
            frontend.updater.phase = phase;
        }
    }
}

fn open_checking(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    let cancel = process_assets.csf_label("TXT_CANCEL", "Cancel");
    App::open_shell_message_box(
        window,
        renderer,
        frontend,
        process_assets,
        options_profile,
        ShellBox::notice(crate::i18n::tr("JIM:UpdateChecking"), cancel),
        ShellMessageBoxPurpose::UpdateCheck,
    );
}

pub(crate) fn cancel_check(frontend: &mut crate::app::frontend::state::FrontendState) {
    if let Phase::Checking { asked, .. } = &mut frontend.updater.phase {
        *asked = false;
    }
}

pub(crate) fn lobby_outdated(frontend: &mut crate::app::frontend::state::FrontendState) {
    if !frontend.external_launch {
        frontend.updater.lobby_outdated(|| start(false));
    }
}

pub(crate) fn open_offer(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    use crate::i18n::{tr, tr_fill};
    let Phase::Offered { offer, .. } = &frontend.updater.phase else {
        return;
    };
    let (question, confirm, skip, changes) = match offer {
        Offer::Update(release) => (
            "JIM:UpdateQuestion",
            "JIM:Update",
            Some("JIM:SkipVersion"),
            release.notes.as_slice(),
        ),
        Offer::Manual { notes, .. } => (
            "JIM:UpdateByHand",
            "JIM:Download",
            Some("JIM:SkipVersion"),
            notes.as_slice(),
        ),

        Offer::NewKey { .. } => ("JIM:UpdateNewKey", "JIM:Download", None, &[][..]),
    };
    let shell_box = ShellBox::message(
        tr_fill(
            "JIM:UpdateAvailable",
            &[
                ("version", &offer.version()),
                ("current", &Version::current()),
                ("question", &tr(question)),
            ],
        ),
        tr(confirm),
        tr("JIM:Later"),
        skip.map(tr).unwrap_or_default(),
    );
    let notes = notes::ReleaseNotes::new(&renderer.bit_font, changes);
    App::destroy_current_shell_dialog(frontend);
    App::open_shell_message_box(
        window,
        renderer,
        frontend,
        process_assets,
        options_profile,
        shell_box,
        ShellMessageBoxPurpose::UpdateOffer(notes),
    );
}

pub(crate) fn answer_offer(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
    answer: usize,
) {
    let Phase::Offered { package, offer } = std::mem::take(&mut frontend.updater.phase) else {
        return;
    };
    frontend.updater.phase = Phase::Finished;
    match (answer, offer) {
        (0, Offer::Update(release)) => download(
            &platform.window,
            renderer,
            frontend,
            process_assets,
            options_profile,
            package,
            release,
        ),
        (0, Offer::Manual { .. }) => open_in_browser(DOWNLOAD_PAGE),
        (0, Offer::NewKey { .. }) => open_in_browser(GITHUB_RELEASES),
        (2, offer @ (Offer::Update(_) | Offer::Manual { .. })) => {
            let profile = options_profile;
            profile.skipped_update = offer.version().to_string();
            if let Some(config) = platform.game_config.as_ref()
                && let Err(error) = profile.commit_skipped_update(config.paths.settings_dir())
            {
                log::warn!("Updater: cannot save the skipped version: {error}");
            }
        }
        _ => {}
    }
}

fn download(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    package: Package,
    release: Release,
) {
    let progress = Arc::new(Progress::default());
    let (sender, result) = mpsc::channel();
    let worker = {
        let progress = Arc::clone(&progress);
        let release = release.clone();
        move || {
            let finish = install::check_replaceable(&package)
                .and_then(|()| install::download_folder())
                .and_then(|folder| {
                    let _ = std::fs::remove_dir_all(&folder);
                    fetch::download(&release, &folder, &progress)
                })
                .and_then(|installer| {

                    anyhow::ensure!(!progress.cancel.load(Ordering::Relaxed), fetch::Cancelled);
                    install::stage(&package, &installer)
                });
            let _ = sender.send(finish);
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("jim-update-download".into())
        .spawn(worker)
    {
        show_failure(
            window,
            renderer,
            frontend,
            process_assets,
            options_profile,
            release.version,
            &anyhow::Error::from(error),
        );
        return;
    }
    open_progress(
        window,
        renderer,
        frontend,
        process_assets,
        options_profile,
        &release,
        0,
    );
    frontend.updater.phase = Phase::Downloading {
        release,
        progress,
        result,
    };
}

fn open_progress(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    release: &Release,
    received: u64,
) {
    let cancel = process_assets.csf_label("TXT_CANCEL", "Cancel");
    App::open_shell_message_box(
        window,
        renderer,
        frontend,
        process_assets,
        options_profile,
        ShellBox::notice(
            progress_text(release.version, received, release.size),
            cancel,
        ),
        ShellMessageBoxPurpose::UpdateProgress,
    );
}

pub(crate) fn cancel_download(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    let Phase::Downloading {
        release, progress, ..
    } = &frontend.updater.phase
    else {
        return;
    };
    let received = progress.received.load(Ordering::Relaxed);
    if received >= release.size {
        let release = release.clone();
        open_progress(
            window,
            renderer,
            frontend,
            process_assets,
            options_profile,
            &release,
            received,
        );
        return;
    }
    progress.cancel.store(true, Ordering::Relaxed);
    log::info!("Updater: download cancelled");
}

fn progress_text(version: Version, received: u64, size: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if received >= size {
        return crate::i18n::tr_fill("JIM:UpdateInstalling", &[("version", &version)]);
    }
    crate::i18n::tr_fill(
        "JIM:UpdateDownloading",
        &[
            ("version", &version),
            ("received", &format!("{:.1}", received as f64 / MIB)),
            ("size", &format!("{:.1}", size as f64 / MIB)),
            ("percent", &(received * 100 / size.max(1))),
        ],
    )
}

fn restart(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    release: &Release,
    finish: &mut Command,
) {
    match finish.spawn() {
        Ok(child) => {

            std::mem::forget(child);
            log::info!("Updater: restarting into JIMAO {}", release.version);
            App::confirm_quit(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
            );
        }
        Err(error) => {
            log::warn!("Updater: cannot start {:?}: {error}", finish.get_program());
            show_failure(
                &platform.window,
                renderer,
                frontend,
                process_assets,
                &persistence.options_profile,
                release.version,
                &anyhow::Error::from(error),
            );
        }
    }
}

fn show_failure(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    version: Version,
    error: &anyhow::Error,
) {
    let reason = error.downcast_ref::<install::Hint>().map_or_else(
        || crate::i18n::tr("JIM:UpdateTryLater"),
        |hint| hint.0.clone(),
    );
    show_notice(
        window,
        renderer,
        frontend,
        process_assets,
        options_profile,
        crate::i18n::tr_fill(
            "JIM:UpdateFailed",
            &[("version", &version), ("reason", &reason)],
        ),
    );
}

fn show_notice(
    window: &crate::app::state::PlatformWindow,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    text: String,
) {
    App::open_shell_notice(
        window,
        renderer,
        frontend,
        process_assets,
        options_profile,
        text,
    );
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn skipped_release() -> (Package, Offer, Option<Version>) {
        let version = Version::parse("99.0.0").unwrap();
        let offer = Offer::Manual {
            version,
            notes: Vec::new(),
        };
        (Package::AppImage(Default::default()), offer, Some(version))
    }

    #[test]
    fn a_lobby_outdated_checks_again_and_offers_a_skipped_release() {
        let (package, offer, skipped) = skipped_release();
        let mut startup = Updater::default();
        startup.found(package.clone(), offer.clone(), skipped);
        assert!(matches!(startup.phase, Phase::Finished));

        let (_sender, result) = mpsc::channel();
        startup.lobby_outdated(|| {
            Ok(Phase::Checking {
                package: package.clone(),
                result,
                asked: false,
            })
        });
        assert!(matches!(
            startup.phase,
            Phase::Checking { asked: false, .. }
        ));
        startup.found(package, offer, skipped);
        assert!(matches!(startup.phase, Phase::Found { .. }));
    }

    #[test]
    fn a_fresh_updater_checks_after_the_lobby_reports_an_old_build() {
        let mut updater = Updater::default();
        assert!(matches!(updater.phase, Phase::NotStarted));

        let (_sender, result) = mpsc::channel();
        updater.lobby_outdated(|| {
            Ok(Phase::Checking {
                package: Package::AppImage(Default::default()),
                result,
                asked: false,
            })
        });
        updater.lobby_outdated(|| panic!("an update check is already in progress"));
        assert!(matches!(updater.phase, Phase::Checking { asked: false, .. }));
    }
}
