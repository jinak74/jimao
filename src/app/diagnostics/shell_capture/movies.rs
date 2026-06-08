use super::*;
use crate::app::App;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::shell_route::ShellRoute;
use crate::ui::campaign_shell::CampaignSide;
use crate::ui::pause_menu::InGameMenuState;
use serde_json::{Value, json};

pub(super) mod abort_return;
mod campaign_restart;
pub(super) use campaign_restart::RestartTarget;
mod jol;
pub(super) use jol::RETIRED_JOL_CHECKPOINTS;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod mod_import;
mod opening;
pub(super) use opening::OpeningTarget;

const LIST_ROW0_POINT: (f32, f32) = (150.0, 137.0);

const LIST_DOWN_ARROW_POINT: (f32, f32) = (509.0, 420.0);

const SETTLE_FRAMES: u32 = 4;

pub(super) const RETAIL_CAMPAIGN_MAPS: [&str; 14] = [
    "ALL01UMD.MAP",
    "ALL02UMD.MAP",
    "ALL03UMD.MAP",
    "ALL04DMD.MAP",
    "ALL05UMD.MAP",
    "ALL06UMD.MAP",
    "ALL07SMD.MAP",
    "SOV01UMD.MAP",
    "SOV02SMD.MAP",
    "SOV03UMD.MAP",
    "SOV04DMD.MAP",
    "SOV05UMD.MAP",
    "SOV06LMD.MAP",
    "SOV07TMD.MAP",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ModsPress {
    Nothing,

    Use,

    Check,

    New,

    Import,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MoviesTarget {
    Page0x101,
    List0x129,
    List0x129Selected,

    FullList {
        down_presses: u8,
    },
    Credits {
        frame: u64,
    },
    SneakPeek {
        frame: usize,
    },

    ExitConfirm,

    Keyboard0xA3 {
        list: bool,
    },

    Mods {
        press: ModsPress,
    },

    SlideOut {
        kind: ShellSlideKind,
        tick: u32,
    },

    ListBackFirstFrame,

    Campaign0x94 {
        press: Option<(i32, i32)>,
        hold_over: Option<(i32, i32)>,
        entry_tick: Option<u32>,
    },

    CatalogFirstLive(usize),

    CampaignStart {
        side: CampaignSide,
        target: CampaignStartTarget,
    },

    CampaignBack,

    LoadSavedGame0xB7 {
        entry_tick: Option<u32>,
        check_sidebar: bool,

        browser_box: bool,
    },

    Options0xD5 {
        entry_tick: Option<u32>,

        hover: Option<(i32, i32)>,

        category: crate::ui::main_menu_dialogs::options::Category,
    },

    NetworkBounce,
}

impl MoviesTarget {
    fn captures_client_catalog(self, process_assets: &ProcessAssets) -> bool {
        matches!(
            self,
            Self::CatalogFirstLive(_)
                | Self::Campaign0x94 {
                    press: None,
                    hold_over: None,
                    entry_tick: None,
                }
        ) && process_assets.client_campaigns().is_some()
    }

    fn campaign_start(self) -> Option<CampaignStartTarget> {
        match self {
            Self::CatalogFirstLive(_) => Some(CampaignStartTarget::FirstLive),
            Self::CampaignStart { target, .. } => Some(target),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CampaignStartTarget {
    LoadingFirst,
    FirstLive,
    InitialSaved,

    ExplicitFirstLive(&'static str),
    AbortReturn,
    Opening(OpeningTarget),
    Restart(RestartTarget),
}

impl CampaignStartTarget {
    fn explicit_scenario(self) -> Option<&'static str> {
        match self {
            Self::ExplicitFirstLive(scenario) => Some(scenario),
            Self::Opening(
                OpeningTarget::RadarAlert
                | OpeningTarget::RadarRestored
                | OpeningTarget::SovietFortresses(_),
            ) => Some("SOV02SMD.MAP"),
            Self::Opening(OpeningTarget::SovietGroups(_)) => Some("SOV07TMD.MAP"),
            Self::Opening(OpeningTarget::TriggerTrace { scenario, .. }) => Some(scenario),
            Self::Restart(RestartTarget::ObjectiveExpiry) => Some("SOV02SMD.MAP"),
            Self::Restart(RestartTarget::AlternateHomeVictory) => Some("SOV06LMD.MAP"),
            Self::Restart(RestartTarget::InheritedTimerVictory) => Some("SOV01UMD.MAP"),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Headquarters,
    Page,
    List,

    ModsOptions,
    Mods,
    Keyboard,
    Credits,
    Movie,
    Campaign,

    CampaignPressed,
    CampaignStarting,
    CampaignInitialSaved,
    CampaignReturning,
    CampaignAbortMenu,
    CampaignLeaving,

    CampaignRestart,
    LoadSavedGame,
    SavedGameLoading,
    SavedGameButtonsChecked,
    Options,

    Settling(u32),
}

pub(super) struct MoviesCapture {
    target: MoviesTarget,
    phase: Phase,
    route: Vec<Value>,

    observed_campaign_startup: Option<Value>,

    observed_campaign_runtime: Option<Value>,
    observed_exit_cascade: bool,
    abort_input: Option<abort_return::AbortReturnInput>,
    restart: Option<campaign_restart::RestartCapture>,
    restart_save_directory: PathBuf,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    mod_import_fixture_directory: PathBuf,
    saves_isolated: bool,
    opening: Option<opening::OpeningCapture>,
}

impl MoviesCapture {
    pub(super) fn new(target: MoviesTarget, output: &Path) -> Self {
        Self {
            target,
            phase: Phase::Headquarters,
            route: Vec::new(),
            observed_campaign_startup: None,
            observed_campaign_runtime: None,
            observed_exit_cascade: false,
            abort_input: None,
            restart: None,
            restart_save_directory: output.with_extension(
                if matches!(
                    target,
                    MoviesTarget::CampaignStart {
                        target: CampaignStartTarget::Opening(_),
                        ..
                    }
                ) {
                    "opening-saves"
                } else {
                    "restart-saves"
                },
            ),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            mod_import_fixture_directory: output.with_extension("mod-import-fixtures"),
            saves_isolated: false,
            opening: match target {
                MoviesTarget::CampaignStart {
                    target: CampaignStartTarget::Opening(target),
                    ..
                } => Some(opening::OpeningCapture::new(
                    target,
                    output.with_extension("opening-saves"),
                )),
                _ => None,
            },
        }
    }

    pub(super) fn timeout(&self) -> Duration {
        if let MoviesTarget::CampaignStart {
            target: CampaignStartTarget::Restart(target),
            ..
        } = self.target
        {
            return target.timeout();
        }
        self.opening
            .as_ref()
            .map_or(Duration::from_secs(60), opening::OpeningCapture::timeout)
    }

    fn slide_settled(frontend: &FrontendState, kind: ShellSlideKind) -> bool {
        frontend.shell_first_paint_slide.is_none()
            && frontend
                .shell_slide_active_shell
                .is_none_or(|active| active == kind)
    }

    fn press_mod_row_and(state: &mut AppState, press: ModsPress) -> Result<()> {
        let layout = crate::app::frontend::shell_layout::mods_layout(
            &state.renderer.gpu,
            state.frontend.wide_menus,
        );
        let mods = &state.frontend.mods;
        let page = mods.page.as_ref().context("the Mods page has no list")?;
        let (geometry, view) = crate::app::frontend::movies_credits_render::family_list_view(
            &state.frontend.shell_controller,
            crate::ui::mods_shell::DIALOG,
        )
        .context("the Mods page has no list")?;

        let row = (press != ModsPress::New)
            .then(|| {
                page.iter()
                    .skip(view.top)
                    .take(geometry.visible_rows)
                    .position(|row| match press {
                        ModsPress::Check => row.folder.is_some(),
                        _ => !mods.in_use(row) && row.needs.is_none(),
                    })
                    .map(|visible| geometry.row(visible))
                    .context("the Mods list shows no row to pick")
            })
            .transpose()?;
        let button = layout
            .page
            .button_rect(match press {
                ModsPress::Check => crate::ui::mods_shell::CHECK,
                ModsPress::New => crate::ui::mods_shell::NEW,
                _ => crate::ui::mods_shell::USE,
            })
            .context("the Mods page lacks the button to press")?;
        for rect in row.into_iter().chain([button]) {
            state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
            state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
            App::handle_mods_mouse(state, Some(true));
            App::handle_mods_mouse(state, Some(false));
        }
        ensure!(
            state.frontend.shell_message_box.is_some(),
            "the Mods page's button opened no box"
        );
        if press == ModsPress::Check {
            use crate::app::frontend::state::{ModFilesBox, ShellMessageBoxPurpose};
            let reading = |state: &AppState| {
                state
                    .frontend
                    .shell_message_box
                    .as_ref()
                    .is_some_and(|open| {
                        matches!(
                            open.purpose,
                            ShellMessageBoxPurpose::ModFiles(ModFilesBox::Reading)
                        )
                    })
            };
            let started = std::time::Instant::now();
            while reading(state) && started.elapsed() < std::time::Duration::from_secs(60) {
                App::poll_mod_files(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.persistence.options_profile,
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            ensure!(!reading(state), "Check Files did not answer in a minute");
        }
        Ok(())
    }

    fn enter_from_headquarters(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let subject = self.target;
        let (action, phase) = match subject {
            MoviesTarget::CampaignStart { .. }
            | MoviesTarget::CatalogFirstLive(_)
            | MoviesTarget::CampaignBack
            | MoviesTarget::Campaign0x94 {
                entry_tick: None, ..
            } => {
                App::open_campaign_page(
                    &mut state.frontend,
                    &state.persistence.options_profile,
                    &mut state.process_assets,
                );
                ensure!(
                    state.frontend.shell_route == ShellRoute::Campaign
                        && state.frontend.campaign.is_some(),
                    "Headquarters Campaign did not open the campaign page"
                );
                ("Campaign", Phase::Campaign)
            }
            MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: None, ..
            } => {
                App::open_load_saved_game_page(state);
                ensure!(
                    state.frontend.shell_route == ShellRoute::LoadSavedGame
                        && state.frontend.load_saved_game.is_some(),
                    "Headquarters Saved Games did not open the save browser"
                );
                ("LoadSavedGame", Phase::LoadSavedGame)
            }
            MoviesTarget::Mods { .. }
            | MoviesTarget::Keyboard0xA3 { .. }
            | MoviesTarget::Options0xD5 {
                entry_tick: None, ..
            } => {
                App::open_launcher_options_dialog(
                    &state.platform,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.audio,
                    &state.persistence.options_profile,
                );
                let phase = if let MoviesTarget::Options0xD5 { category, .. } = subject {
                    if Category::ALL.contains(&category)
                        && let Some(dialog) = state.frontend.options_dialog.as_mut()
                    {
                        dialog.select_category(category);
                    }
                    Phase::Options
                } else {
                    Phase::ModsOptions
                };
                ("AdvancedOptions", phase)
            }
            MoviesTarget::SlideOut { .. }
            | MoviesTarget::ListBackFirstFrame
            | MoviesTarget::Campaign0x94 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::Options0xD5 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::ExitConfirm
            | MoviesTarget::NetworkBounce => {
                bail!("the retired lobby does not provide the {subject:?} capture checkpoint");
            }
            MoviesTarget::Page0x101
            | MoviesTarget::List0x129
            | MoviesTarget::List0x129Selected
            | MoviesTarget::FullList { .. }
            | MoviesTarget::Credits { .. }
            | MoviesTarget::SneakPeek { .. } => {
                App::open_movies_credits_page(&mut state.frontend);
                ("MoviesAndCredits", Phase::Page)
            }
        };
        self.route
            .push(json!({"frame": frame, "action": "Headquarters"}));
        self.route
            .push(json!({"page": "headquarters", "frame": frame, "action": action}));
        self.phase = phase;
        Ok(())
    }

    fn campaign_launch_admitted(state: &AppState) -> bool {
        state.frontend.shell_exit.is_some()
            || (state.frontend.campaign.is_none()
                && (state.frontend.loading_session.is_some()
                    || state.frontend.fullscreen_movie.is_some()
                    || matches!(
                        state.frontend.screen,
                        GameScreen::Loading | GameScreen::InGame
                    )))
    }

    fn press_catalog_row(state: &mut AppState, index: usize) -> Result<()> {
        use crate::app::frontend::movies_credits_render::family_list_view;
        use crate::ui::campaign_shell::{CAMPAIGN_DIALOG, screen::Layout};
        use crate::ui::movies_credits_shell::family_list_selected;
        let view = |state: &AppState| {
            family_list_view(&state.frontend.shell_controller, CAMPAIGN_DIALOG)
                .context("campaign list missing")
        };
        let (geometry, list) = view(state)?;
        if !(list.top..list.top + geometry.visible_rows).contains(&index) {
            let notches = if index > list.top {
                -(((index - list.top) / 3) as f32)
            } else {
                (list.top - index).div_ceil(3) as f32
            };
            App::campaign_catalog_wheel(&mut state.frontend, notches);
        }
        let (geometry, list) = view(state)?;
        let visible = index
            .checked_sub(list.top)
            .filter(|row| *row < geometry.visible_rows)
            .context("mission is outside the scrolled list")?;
        let config = &state.renderer.gpu.config;
        let start = Layout::new(config.width, config.height).start;
        for (rect, selecting) in [(geometry.row(visible), true), (start, false)] {
            state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
            state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
            App::handle_campaign_mouse_move(
                &state.renderer.gpu,
                &mut state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
            App::handle_campaign_mouse_down(
                &state.renderer.gpu,
                &mut state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
            App::handle_campaign_mouse_up(state);
            ensure!(
                !selecting
                    || family_list_selected(&state.frontend.shell_controller, CAMPAIGN_DIALOG)
                        == Some(index),
                "mission row press selected a different mission"
            );
        }
        ensure!(
            Self::campaign_launch_admitted(state),
            "Start did not leave the campaign list"
        );
        Ok(())
    }

    pub(super) fn restore_neutral_pointer(gpu: &GpuContext, input: &mut MatchInputState) {
        let config = &gpu.config;

        let (x, y) = match (config.width, config.height) {
            (EXPECTED_WIDTH, EXPECTED_HEIGHT) | (640, 480) => {
                (EXPECTED_CURSOR_X, EXPECTED_CURSOR_Y)
            }
            (width, height) => (width / 2, height / 2),
        };
        input.cursor_x = x as f32;
        input.cursor_y = y as f32;
    }

    pub(super) fn after_present(
        &mut self,
        state: &mut AppState,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.phase == Phase::SavedGameLoading {
            if state.frontend.screen == GameScreen::InGame {
                let first_dialog = check_loaded_sidebar_buttons(state)?;
                Self::restore_neutral_pointer(&state.renderer.gpu, &mut state.match_state.input);
                self.route.push(json!({
                    "frame": frame,
                    "action": format!("loaded sidebar buttons opened {first_dialog:?} and Options")
                }));
                self.phase = Phase::SavedGameButtonsChecked;
            }
            return Ok(());
        }
        if self.phase == Phase::SavedGameButtonsChecked {
            return Ok(());
        }
        if self.target.campaign_start().is_some() && !self.saves_isolated {
            state
                .persistence
                .isolate_capture_saves(&self.restart_save_directory)?;
            self.saves_isolated = true;
        }
        if let Some(restart) = self.restart.as_mut() {
            return restart.after_present(state, rendered, &mut self.route, frame);
        }
        if matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::InitialSaved,
                ..
            }
        ) && self.phase == Phase::CampaignStarting
            && state.frontend.screen == GameScreen::InGame
        {
            self.observed_campaign_runtime = Some(campaign_runtime_receipt(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &state.match_state,
                &state.persistence,
            )?);
            let owner = crate::app::input::commands::preferred_local_owner_name(&state.match_state)
                .context("initial save control has no local player")?;

            crate::app::input::commands::schedule_command(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
                &owner,
                crate::sim::command::Command::SetGameSpeed { speed: 2 },
            );
            crate::app::match_runtime::sim_tick::advance_in_game_runtime_exact_step(state)?;
            self.route.push(
                json!({"frame": frame, "action": "initial campaign Logic step",
                "input": "ordinary Options SetGameSpeed producer", "speed": 2}),
            );
            let entries = state.persistence.repository.browser_entries();
            ensure!(entries.len() == 1, "initial save did not create one slot");
            let path = entries[0].0.path.clone();
            let bytes = state.persistence.repository.read(&path)?;
            let modified = std::fs::metadata(&path)?.modified()?;
            crate::app::persistence::commands::try_load_save_file(state, &path)
                .context("load the initial automatic save through the ordinary loader")?;
            crate::app::match_runtime::sim_tick::advance_in_game_runtime_exact_step(state)?;
            ensure!(
                state.persistence.repository.read(&path)? == bytes
                    && std::fs::metadata(&path)?.modified()? == modified,
                "loading the initial save rewrote it on the next Logic step"
            );
            self.route.push(
                json!({"frame": frame, "action": "initial save loaded and resumed",
                "save_file_unchanged": true}),
            );
            self.phase = Phase::CampaignInitialSaved;
            return Ok(());
        }
        if self.phase == Phase::CampaignInitialSaved {
            return Ok(());
        }
        let starting_campaign =
            self.target.campaign_start().is_some() && self.phase == Phase::CampaignStarting;
        let aborting_campaign = matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::AbortReturn,
                ..
            }
        ) && matches!(
            self.phase,
            Phase::CampaignAbortMenu | Phase::CampaignLeaving
        );
        ensure!(
            state.frontend.screen == GameScreen::MainMenu
                || ((starting_campaign || aborting_campaign)
                    && matches!(
                        state.frontend.screen,
                        GameScreen::Loading | GameScreen::InGame
                    )),
            "movies capture left its admitted shell/loading route"
        );
        ensure!(
            state.frontend.main_menu_shell_error.is_none(),
            "movies capture encountered the shell fallback"
        );
        if starting_campaign {
            if let MoviesTarget::CatalogFirstLive(row) = self.target
                && let Some(notice) = state.frontend.shell_message_box.as_ref()
            {
                let mission = state
                    .process_assets
                    .client_campaigns()
                    .and_then(|rows| rows.get(row))
                    .context("selected catalog mission is missing")?;
                bail!(
                    "Campaign row {row} ({} / {}) returned to the shell: {}",
                    mission.id,
                    mission.scenario,
                    notice.shell_box.body
                );
            }
            if let Some(startup) =
                crate::app::loading::pump::loading_campaign_startup(&state.frontend)
            {
                let observed = campaign_startup_receipt(startup);
                if let Some(prior) = self.observed_campaign_startup.as_ref() {
                    ensure!(
                        prior == &observed,
                        "selected campaign changed during loading"
                    );
                } else {
                    self.route
                        .push(json!({"frame": frame, "action": "campaign loading admitted"}));
                    self.observed_campaign_startup = Some(observed);
                }
            }
            if rendered == PresentedShell::FullscreenMovie {
                let displayed_frame = state
                    .frontend
                    .fullscreen_movie
                    .as_ref()
                    .context("campaign movie ended before its presented frame")?
                    .displayed_frame();

                ensure!(
                    state.platform.live_modifiers.is_empty(),
                    "movie skip requires bare Escape"
                );
                App::fullscreen_movie_key(
                    state.platform.live_modifiers,
                    &mut state.frontend.fullscreen_movie,
                    winit::keyboard::KeyCode::Escape,
                    true,
                );
                App::fullscreen_movie_key(
                    state.platform.live_modifiers,
                    &mut state.frontend.fullscreen_movie,
                    winit::keyboard::KeyCode::Escape,
                    false,
                );
                self.route
                    .push(json!({"frame": frame, "action": "movie Escape release",
                    "movie_frame": displayed_frame}));
            }
            if matches!(
                self.target,
                MoviesTarget::CampaignStart {
                    target: CampaignStartTarget::AbortReturn,
                    ..
                }
            ) && state.frontend.screen == GameScreen::InGame
            {
                ensure!(
                    self.observed_campaign_startup.is_some(),
                    "installed campaign was not observed loading"
                );
                self.observed_campaign_runtime = Some(campaign_runtime_receipt(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &state.match_state,
                    &state.persistence,
                )?);
                self.route
                    .push(json!({"frame": frame, "action": "first live observed", "tick": 0}));
                self.abort_input = Some(abort_return::AbortReturnInput::begin(
                    state,
                    &mut self.route,
                    frame,
                    abort_return::AbortGoal::Choose(Some(
                        crate::ui::shell::abort::AbortButton::Leave,
                    )),
                    true,
                )?);
                self.phase = Phase::CampaignAbortMenu;
            }
            if let MoviesTarget::CampaignStart {
                target: CampaignStartTarget::Restart(target),
                ..
            } = self.target
                && state.frontend.screen == GameScreen::InGame
            {
                ensure!(
                    self.observed_campaign_startup.is_some(),
                    "installed campaign was not observed loading"
                );
                self.observed_campaign_runtime = Some(campaign_runtime_receipt(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &state.match_state,
                    &state.persistence,
                )?);
                self.restart = Some(campaign_restart::RestartCapture::begin(
                    target,
                    state,
                    &mut self.route,
                    frame,
                    &self.restart_save_directory,
                )?);
                self.phase = Phase::CampaignRestart;
            }
            if state.frontend.screen == GameScreen::InGame
                && let Some(opening) = self.opening.as_mut()
            {
                ensure!(
                    self.observed_campaign_startup.is_some(),
                    "opening was not preceded by ordinary campaign loading"
                );
                opening.after_present(state)?;
            }
            return Ok(());
        }
        if aborting_campaign {
            return self.campaign_abort_after_present(state, rendered, frame);
        }
        match (self.phase, rendered) {
            (Phase::Headquarters, PresentedShell::Headquarters) => {
                self.enter_from_headquarters(state, frame)?;
            }
            (Phase::Page, PresentedShell::MoviesAndCredits) => {
                if Self::slide_settled(&state.frontend, ShellSlideKind::MoviesAndCredits) {
                    let action = match self.target {
                        MoviesTarget::Page0x101 => {
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                            return Ok(());
                        }
                        MoviesTarget::List0x129 | MoviesTarget::List0x129Selected => {
                            self.phase = Phase::List;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::PlayMovies
                        }
                        MoviesTarget::FullList { .. } => {
                            use crate::ui::movies_credits_shell::MovieCatalog;
                            let catalog = MovieCatalog::for_launch();
                            let progress = catalog.full_progress();
                            state.persistence.options_profile.movie_progress[catalog as usize] =
                                progress;
                            self.route.push(json!({"frame": frame,
                                "action": "diagnostic movie progress override", "progress": [progress.soviet, progress.allied]}));
                            self.phase = Phase::List;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::PlayMovies
                        }
                        MoviesTarget::Credits { .. } => {
                            self.phase = Phase::Credits;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::ViewCredits
                        }
                        MoviesTarget::SneakPeek { .. } => {
                            self.phase = Phase::Movie;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::SneakPeeks
                        }
                        MoviesTarget::ExitConfirm
                        | MoviesTarget::Mods { .. }
                        | MoviesTarget::Keyboard0xA3 { .. }
                        | MoviesTarget::SlideOut { .. }
                        | MoviesTarget::ListBackFirstFrame
                        | MoviesTarget::Campaign0x94 { .. }
                        | MoviesTarget::CampaignStart { .. }
                        | MoviesTarget::CatalogFirstLive(_)
                        | MoviesTarget::CampaignBack
                        | MoviesTarget::LoadSavedGame0xB7 { .. }
                        | MoviesTarget::Options0xD5 { .. }
                        | MoviesTarget::NetworkBounce => {
                            bail!("{:?} capture reached the 0x101 page", self.target)
                        }
                    };
                    self.route.push(
                        json!({"dialog": 0x101, "frame": frame, "action": format!("{action:?}")}),
                    );
                    let step = App::handle_movies_credits_action(
                        &state.renderer.gpu,
                        &mut state.frontend,
                        &state.persistence.options_profile,
                        action,
                    );
                    if let Some(step) = step {
                        App::apply_step(state, step);
                    }
                }
            }
            (Phase::Campaign, PresentedShell::Other | PresentedShell::Campaign)
                if matches!(
                    self.target,
                    MoviesTarget::Campaign0x94 {
                        entry_tick: Some(_),
                        ..
                    }
                ) =>
            {
                let MoviesTarget::Campaign0x94 {
                    entry_tick: Some(target),
                    ..
                } = self.target
                else {
                    unreachable!("matched above");
                };
                let tick = state
                    .frontend
                    .shell_first_paint_slide
                    .as_ref()
                    .filter(|_| {
                        state.frontend.shell_slide_active_shell == Some(ShellSlideKind::Campaign)
                    })
                    .map(|wave| wave.tick());
                if let Some(tick) = tick {
                    ensure!(tick <= target, "entry slide passed tick {target}");
                    if tick == target {
                        if let Some(wave) = state.frontend.shell_first_paint_slide.as_mut() {
                            wave.hold_for_capture();
                        }
                        self.route.push(json!({"dialog": 0x94, "frame": frame,
                            "action": "hold entry slide", "tick": tick}));
                        self.phase = Phase::Settling(SETTLE_FRAMES);
                    }
                }
            }
            (Phase::LoadSavedGame, PresentedShell::Other | PresentedShell::LoadSavedGame) => {
                let MoviesTarget::LoadSavedGame0xB7 {
                    entry_tick,
                    check_sidebar,
                    browser_box,
                } = self.target
                else {
                    bail!("load phase without a load target");
                };
                if let Some(target) = entry_tick {
                    let tick = state
                        .frontend
                        .shell_first_paint_slide
                        .as_ref()
                        .filter(|_| {
                            state.frontend.shell_slide_active_shell
                                == Some(ShellSlideKind::LoadSavedGame)
                        })
                        .map(|wave| wave.tick());
                    if let Some(tick) = tick {
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target {
                            if let Some(wave) = state.frontend.shell_first_paint_slide.as_mut() {
                                wave.hold_for_capture();
                            }
                            self.route.push(json!({"dialog": 0xb7, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                        }
                    }
                } else if rendered == PresentedShell::LoadSavedGame
                    && Self::slide_settled(&state.frontend, ShellSlideKind::LoadSavedGame)
                {
                    if check_sidebar {
                        ensure!(
                            state
                                .frontend
                                .load_saved_game
                                .as_ref()
                                .and_then(|browser| browser.selected_entry())
                                .is_some(),
                            "there is no selected save in the headquarters browser"
                        );
                        state.match_state.match_presentation.modal_latch = false;
                        let layout = crate::app::frontend::shell_layout::load_saved_game_layout(
                            &state.renderer.gpu,
                            &state.frontend,
                        );
                        set_window_pointer_to_rect_center(
                            &state.renderer,
                            &state.frontend.screen,
                            &mut state.match_state.input,
                            layout.browser.action,
                        );
                        App::handle_load_saved_game_mouse(state, true);
                        App::handle_load_saved_game_mouse(state, false);
                        ensure!(
                            state.persistence.pending_load.is_some(),
                            "Load did not queue the selected save"
                        );
                        self.route.push(json!({"frame": frame, "action": "Load queued through the save browser"}));
                        self.phase = Phase::SavedGameLoading;
                        return Ok(());
                    }
                    Self::restore_neutral_pointer(
                        &state.renderer.gpu,
                        &mut state.match_state.input,
                    );
                    if browser_box && let Some(browser) = state.frontend.load_saved_game.as_mut() {
                        use crate::ui::skirmish_shell as skirmish;
                        browser.show_prompt(skirmish::SavedSeedPrompt {
                            purpose: skirmish::SavedSeedPromptPurpose::Error,
                            body: "This box loads nothing.".into(),
                            affirmative: "Yes".into(),
                            negative: Some("No".into()),
                        });
                    }
                    App::handle_load_saved_game_mouse_move(state);
                    self.route.push(
                        json!({"dialog": 0xb7, "frame": frame, "action": "pointer at neutral"}),
                    );
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Options, PresentedShell::Other | PresentedShell::Options) => {
                use crate::ui::main_menu_dialogs::options::LauncherButton;
                let MoviesTarget::Options0xD5 {
                    entry_tick,
                    hover,
                    category,
                } = self.target
                else {
                    bail!("options phase without an options target");
                };
                let showing = state
                    .frontend
                    .options_dialog
                    .as_ref()
                    .map(|dialog| dialog.category());
                if let Some(target) = entry_tick {
                    let tick = state
                        .frontend
                        .shell_first_paint_slide
                        .as_ref()
                        .filter(|_| {
                            state.frontend.shell_slide_active_shell == Some(ShellSlideKind::Options)
                        })
                        .map(|wave| wave.tick());
                    if let Some(tick) = tick {
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target {
                            if let Some(wave) = state.frontend.shell_first_paint_slide.as_mut() {
                                wave.hold_for_capture();
                            }
                            self.route.push(json!({"dialog": 0xd5, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                        }
                    }
                } else if rendered == PresentedShell::Options
                    && let Some(showing) = showing.filter(|&showing| showing != category)
                    && state.frontend.shell_exit.is_none()
                    && Self::slide_settled(&state.frontend, ShellSlideKind::Options)
                {
                    let layout = crate::app::frontend::shell_layout::launcher_options_layout(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &state.persistence.options_profile,
                        showing,
                    );
                    let rect = layout
                        .button_rect(LauncherButton::Category(category))
                        .context("D5 page button")?;
                    state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
                    state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
                    App::handle_launcher_options_mouse(state, None);
                    App::handle_launcher_options_mouse(state, Some(true));
                    App::handle_launcher_options_mouse(state, Some(false));
                    ensure!(
                        state.frontend.shell_exit.is_some()
                            || state
                                .frontend
                                .options_dialog
                                .as_ref()
                                .is_some_and(|dialog| dialog.category() == category),
                        "the settings page button did not select the requested category"
                    );
                    self.route.push(json!({"dialog": 0xd5, "frame": frame,
                        "action": "page button through ordinary pointer handler",
                        "page": format!("{category:?}")}));
                } else if rendered == PresentedShell::Options
                    && showing == Some(category)
                    && state.frontend.shell_exit.is_none()
                    && Self::slide_settled(&state.frontend, ShellSlideKind::Options)
                {
                    Self::restore_neutral_pointer(
                        &state.renderer.gpu,
                        &mut state.match_state.input,
                    );
                    if let Some((x, y)) = hover {
                        state.match_state.input.cursor_x = x as f32;
                        state.match_state.input.cursor_y = y as f32;
                    }
                    App::handle_launcher_options_mouse(state, None);
                    self.route.push(json!({"dialog": 0xd5, "frame": frame,
                        "action": "pointer rests", "point": [
                            state.match_state.input.cursor_x, state.match_state.input.cursor_y]}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Campaign, PresentedShell::Campaign) => {
                if Self::slide_settled(&state.frontend, ShellSlideKind::Campaign) {
                    if let MoviesTarget::CampaignStart { side, target } = self.target
                        && let Some(scenario) = target.explicit_scenario()
                    {
                        let side = match side {
                            crate::ui::campaign_shell::CampaignSide::Allied => 0,
                            crate::ui::campaign_shell::CampaignSide::Soviet
                            | crate::ui::campaign_shell::CampaignSide::BootCamp => 1,
                        };
                        let request = crate::app::frontend::cncnet_spawn::SpawnRequest::parse(
                            &format!(
                                "[Settings]\nIsSinglePlayer=Yes\nScenario={scenario}\nSide={side}\nDifficultyModeHuman=1\nDifficultyModeComputer=1\nGameSpeed=2\nSeed=1\n"
                            ),
                        )?;
                        App::start_spawn_session(state, request)?;
                        self.route.push(json!({"frame": frame,
                            "action": "explicit campaign spawn", "scenario": scenario,
                            "difficulty": 1, "seed": 1}));
                        self.phase = Phase::CampaignStarting;
                        return Ok(());
                    }
                    if let MoviesTarget::CatalogFirstLive(index) = self.target {
                        let row = state
                            .process_assets
                            .client_campaigns()
                            .and_then(|rows| rows.get(index))
                            .context("campaign catalog has no such row")?;
                        ensure!(row.enabled, "campaign catalog row {index} is disabled");
                        log::info!(
                            "Campaign capture selecting row {index}: {} ({})",
                            row.id,
                            row.scenario
                        );
                        self.route.push(json!({"dialog": 0x94, "frame": frame, "action": "select mission row and press Start",
                            "row": index, "id": row.id, "title": row.description, "scenario": row.scenario}));
                        Self::press_catalog_row(state, index)?;
                        Self::restore_neutral_pointer(
                            &state.renderer.gpu,
                            &mut state.match_state.input,
                        );
                        self.phase = Phase::CampaignStarting;
                        return Ok(());
                    }
                    let config = &state.renderer.gpu.config;
                    let layout = crate::ui::campaign_shell::screen::Layout::new(config.width, config.height);
                    if let MoviesTarget::CampaignStart { side, .. } = self.target {
                        let campaign = state.frontend.campaign.as_ref().context("campaign page missing")?;
                        let rect = layout.track(campaign.menu(), side.slot()).context("campaign track geometry missing")?;
                        let point = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                        state.match_state.input.cursor_x = point.0 as f32;
                        state.match_state.input.cursor_y = point.1 as f32;
                        App::handle_campaign_mouse_move(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        App::handle_campaign_mouse_down(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        let campaign = state
                            .frontend
                            .campaign
                            .as_ref()
                            .context("campaign page missing after press")?;
                        let pressed = crate::ui::shell::menu_page::pressed_id(
                            &state.frontend.shell_controller,
                            crate::ui::campaign_shell::CAMPAIGN_DIALOG,
                        );
                        ensure!(
                            pressed == Some(side.emblem()),
                            "emblem press was not admitted"
                        );
                        self.route.push(json!({"dialog": 0x94, "frame": frame,
                            "action": "emblem press", "emblem": side.emblem(),
                            "campaign": side.campaign_name(), "point": [point.0, point.1],
                            "difficulty": campaign.difficulty()}));
                        self.phase = Phase::CampaignPressed;
                        return Ok(());
                    }
                    if self.target == MoviesTarget::CampaignBack {
                        let rect = layout.back;
                        let point = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                        state.match_state.input.cursor_x = point.0 as f32;
                        state.match_state.input.cursor_y = point.1 as f32;
                        App::handle_campaign_mouse_move(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        App::handle_campaign_mouse_down(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        App::handle_campaign_mouse_up(state);
                        ensure!(
                            state.frontend.shell_exit.is_some()
                                || (state.frontend.shell_route == ShellRoute::MainMenu
                                    && state.frontend.campaign.is_none()),
                            "campaign Back did not return to headquarters"
                        );
                        self.route
                            .push(json!({"dialog": 0x94, "frame": frame, "action": "Back",
                            "point": [point.0, point.1]}));
                        Self::restore_neutral_pointer(
                            &state.renderer.gpu,
                            &mut state.match_state.input,
                        );
                        self.phase = Phase::CampaignReturning;
                        return Ok(());
                    }
                    if let MoviesTarget::Campaign0x94 {
                        press: Some(point),
                        hold_over,
                        ..
                    } = self.target
                    {
                        let legacy = crate::ui::campaign_shell::compute_layout(800, 600).slider;
                        let segment = ((point.0 - legacy.x) * 3 / legacy.w).clamp(0, 2) as usize;
                        let button = layout.difficulty[segment];
                        let point = (button.x + button.w / 2, button.y + button.h / 2);
                        state.match_state.input.cursor_x = point.0 as f32;
                        state.match_state.input.cursor_y = point.1 as f32;
                        if let Some(over) = hold_over {
                            App::handle_campaign_mouse_move(
                                &state.renderer.gpu,
                                &mut state.frontend,
                                &state.match_state,
                                &state.process_assets,
                                &mut state.audio.sfx_player,
                            );
                            App::handle_campaign_mouse_down(
                                &state.renderer.gpu,
                                &mut state.frontend,
                                &state.match_state,
                                &state.process_assets,
                                &mut state.audio.sfx_player,
                            );
                            state.match_state.input.cursor_x = over.0 as f32;
                            state.match_state.input.cursor_y = over.1 as f32;
                            App::handle_campaign_mouse_move(
                                &state.renderer.gpu,
                                &mut state.frontend,
                                &state.match_state,
                                &state.process_assets,
                                &mut state.audio.sfx_player,
                            );
                            self.route.push(json!({"dialog": 0x94, "frame": frame,
                                "action": "hold difficulty", "point": [point.0, point.1],
                                "over": [over.0, over.1]}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                            return Ok(());
                        }

                        App::handle_campaign_mouse_down(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        App::handle_campaign_mouse_up(state);
                        self.route.push(json!({"dialog": 0x94, "frame": frame,
                            "action": "choose difficulty", "point": [point.0, point.1]}));
                    }
                    Self::restore_neutral_pointer(
                        &state.renderer.gpu,
                        &mut state.match_state.input,
                    );
                    App::handle_campaign_mouse_move(
                        &state.renderer.gpu,
                        &mut state.frontend,
                        &state.match_state,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                    );
                    self.route.push(
                        json!({"dialog": 0x94, "frame": frame, "action": "pointer at neutral"}),
                    );
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::CampaignPressed, PresentedShell::Campaign) => {
                let MoviesTarget::CampaignStart { side, .. } = self.target else {
                    bail!("emblem press without a campaign start target");
                };
                let pressed = crate::ui::shell::menu_page::pressed_id(
                    &state.frontend.shell_controller,
                    crate::ui::campaign_shell::CAMPAIGN_DIALOG,
                );
                ensure!(
                    pressed == Some(side.emblem()),
                    "campaign emblem press changed before release"
                );
                App::handle_campaign_mouse_up(state);
                ensure!(
                    state.frontend.campaign.as_ref().and_then(|page| page.selected_side()) == Some(side.slot()),
                    "campaign track release selected a different operation"
                );
                let config = &state.renderer.gpu.config;
                let start = crate::ui::campaign_shell::screen::Layout::new(config.width, config.height).start;
                state.match_state.input.cursor_x = (start.x + start.w / 2) as f32;
                state.match_state.input.cursor_y = (start.y + start.h / 2) as f32;
                App::handle_campaign_mouse_down(
                    &state.renderer.gpu, &mut state.frontend, &state.match_state,
                    &state.process_assets, &mut state.audio.sfx_player,
                );
                App::handle_campaign_mouse_up(state);
                ensure!(
                    Self::campaign_launch_admitted(state),
                    "campaign Start did not admit ordinary loading"
                );
                self.route.push(
                    json!({"dialog": 0x94, "frame": frame, "action": "emblem release",
                    "emblem": side.emblem(), "campaign": side.campaign_name(),
                    "difficulty": state.persistence.options_profile.difficulty}),
                );
                Self::restore_neutral_pointer(&state.renderer.gpu, &mut state.match_state.input);
                self.phase = Phase::CampaignStarting;
            }
            (Phase::CampaignReturning, PresentedShell::Headquarters) => {
                ensure!(
                    state.frontend.shell_route == ShellRoute::MainMenu
                        && state.frontend.campaign.is_none()
                        && state.frontend.loading_session.is_none(),
                    "campaign Back did not settle at headquarters"
                );
                self.route.push(
                    json!({"page": "headquarters", "frame": frame, "action": "Back returned"}),
                );
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            (Phase::ModsOptions, PresentedShell::Options) => {
                use crate::ui::main_menu_dialogs::options::{LauncherButton, LauncherParentResult};
                let showing = state
                    .frontend
                    .options_dialog
                    .as_ref()
                    .map(|dialog| dialog.category());
                if let Some(showing) = showing
                    && state.frontend.shell_exit.is_none()
                    && Self::slide_settled(&state.frontend, ShellSlideKind::Options)
                {
                    let layout = crate::app::frontend::shell_layout::launcher_options_layout(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &state.persistence.options_profile,
                        showing,
                    );
                    let keyboard = matches!(self.target, MoviesTarget::Keyboard0xA3 { .. });
                    let (result, action, next) = if keyboard {
                        (
                            LauncherParentResult::Keyboard,
                            "Keyboard through ordinary pointer handler",
                            Phase::Keyboard,
                        )
                    } else {
                        (
                            LauncherParentResult::Mods,
                            "Mods through ordinary pointer handler",
                            Phase::Mods,
                        )
                    };
                    let rect = layout
                        .button_rect(LauncherButton::Exit(result))
                        .context("D5 page button")?;
                    state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
                    state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
                    App::handle_launcher_options_mouse(state, None);
                    App::handle_launcher_options_mouse(state, Some(true));
                    App::handle_launcher_options_mouse(state, Some(false));
                    let opened = if keyboard {
                        state.frontend.keyboard_dialog.is_some()
                    } else {
                        state.frontend.shell_route == ShellRoute::Mods
                    };
                    ensure!(
                        state.frontend.shell_exit.is_some() || opened,
                        "the advanced settings button did not open its destination"
                    );
                    self.route.push(json!({"dialog": 0xd5, "frame": frame,
                        "action": action}));
                    self.phase = next;
                }
            }
            (Phase::Keyboard, PresentedShell::Other) => {
                use crate::app::input::precedence::{self, ModalPage};
                use crate::ui::shell::keyboard::{KeyboardControl, KeyboardParent};
                let page = precedence::modal_page(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                );
                if page == Some(ModalPage::Keyboard)
                    && state
                        .frontend
                        .keyboard_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.parent == KeyboardParent::Launcher)
                {
                    if self.target == (MoviesTarget::Keyboard0xA3 { list: true }) {
                        let rect = crate::app::input::keyboard::layout(
                            &state.platform,
                            &state.renderer,
                            &state.frontend,
                            &state.match_state,
                            &state.persistence,
                        )
                        .and_then(|layout| layout.rect(KeyboardControl::Category.id()))
                        .context("A3 category")?;
                        state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
                        state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
                        let left = winit::event::MouseButton::Left;
                        crate::app::input::keyboard::mouse(state, left, true);
                        crate::app::input::keyboard::mouse(state, left, false);
                        ensure!(
                            (state.frontend.keyboard_dialog.as_ref())
                                .is_some_and(|dialog| dialog.category_open()),
                            "the category list did not open"
                        );
                    }
                    Self::restore_neutral_pointer(
                        &state.renderer.gpu,
                        &mut state.match_state.input,
                    );
                    crate::app::input::keyboard::cursor_moved(state);
                    self.route
                        .push(json!({"frame": frame, "action": "launcher keyboard presented"}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Mods, PresentedShell::Mods) => {
                if Self::slide_settled(&state.frontend, ShellSlideKind::Mods) {
                    if let MoviesTarget::Mods {
                        press: press @ (ModsPress::Use | ModsPress::Check | ModsPress::New),
                    } = self.target
                    {
                        Self::press_mod_row_and(state, press)?;
                        self.route
                            .push(json!({"dialog": crate::ui::mods_shell::DIALOG.0,
                            "frame": frame, "action": "press a row, then the page's button"}));
                        Self::restore_neutral_pointer(
                            &state.renderer.gpu,
                            &mut state.match_state.input,
                        );
                    } else if self.target == (MoviesTarget::Mods { press: ModsPress::Import }) {
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        self.route.push(mod_import::preview(
                            state,
                            frame,
                            &self.mod_import_fixture_directory,
                        )?);
                        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                        bail!("the mod import capture requires desktop file-drop input");
                    } else {
                        Self::restore_neutral_pointer(
                            &state.renderer.gpu,
                            &mut state.match_state.input,
                        );
                        App::handle_mods_mouse(state, None);
                    }
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::List, PresentedShell::MovieList) => {
                if Self::slide_settled(&state.frontend, ShellSlideKind::MovieList) {
                    let list_mouse = |state: &mut AppState, down: Option<bool>| {
                        let step = App::handle_movie_list_mouse(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                            state.persistence.options_profile.wide_main_menu,
                            down,
                        );
                        if let Some(step) = step {
                            App::apply_step(state, step);
                        }
                    };

                    let list = crate::app::frontend::shell_layout::movie_list_layout(
                        &state.renderer.gpu,
                        state.persistence.options_profile.wide_main_menu,
                    )
                    .list;
                    let base =
                        crate::ui::movies_credits_shell::compute_movie_list_layout(800, 600).list;
                    let on_list = |(x, y): (f32, f32)| {
                        let grow = list.w as f32 / base.w as f32;
                        (
                            list.x as f32 + (x - base.x as f32) * grow,
                            list.y as f32 + (y - base.y as f32) * grow,
                        )
                    };
                    if let MoviesTarget::FullList { down_presses } = self.target {
                        let point = on_list(LIST_DOWN_ARROW_POINT);
                        state.match_state.input.cursor_x = point.0;
                        state.match_state.input.cursor_y = point.1;
                        for _ in 0..down_presses {
                            list_mouse(state, Some(true));
                            list_mouse(state, Some(false));
                        }
                        self.route.push(json!({"dialog": 0x129, "frame": frame,
                            "action": "press down arrow", "count": down_presses,
                            "point": [point.0, point.1]}));
                    }
                    if self.target == MoviesTarget::List0x129Selected {
                        let point = on_list(LIST_ROW0_POINT);
                        state.match_state.input.cursor_x = point.0;
                        state.match_state.input.cursor_y = point.1;
                        list_mouse(state, Some(true));
                        list_mouse(state, Some(false));
                        self.route.push(json!({"dialog": 0x129, "frame": frame,
                            "action": "press row", "point": [point.0, point.1]}));
                    }

                    Self::restore_neutral_pointer(
                        &state.renderer.gpu,
                        &mut state.match_state.input,
                    );
                    list_mouse(state, None);
                    self.route.push(
                        json!({"dialog": 0x129, "frame": frame, "action": "pointer at neutral"}),
                    );
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Credits, PresentedShell::CreditsRoll) => {
                let MoviesTarget::Credits { frame: target } = self.target else {
                    bail!("credits phase without a credits target");
                };
                let session = state
                    .frontend
                    .credits_roll
                    .as_mut()
                    .context("credits roll ended before capture")?;
                session.roll.hold_at_frame_for_capture(target);
                ensure!(
                    session.roll.frame() == target,
                    "credits roll could not reach frame {target}"
                );

                session.last_drawn.clear();
                self.route.push(
                    json!({"presentation": "Show_Credits", "frame": frame, "roll_frame": target}),
                );
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            (Phase::Movie, PresentedShell::FullscreenMovie) => {
                let MoviesTarget::SneakPeek { frame: target } = self.target else {
                    bail!("movie phase without a movie target");
                };
                let movie = state
                    .frontend
                    .fullscreen_movie
                    .as_mut()
                    .context("Play_Movie ended before capture")?;
                movie.hold_at_frame_for_capture(&state.renderer.gpu, target)?;
                ensure!(
                    movie.displayed_frame() == target,
                    "Play_Movie could not reach frame {target}"
                );
                self.route.push(
                    json!({"presentation": "Play_Movie", "frame": frame, "movie_frame": target}),
                );
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            (Phase::Settling(remaining), _) if remaining > 0 => {
                self.phase = Phase::Settling(remaining - 1);
            }
            _ => {}
        }
        Ok(())
    }

    fn campaign_abort_after_present(
        &mut self,
        state: &mut AppState,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.phase == Phase::CampaignAbortMenu {
            if self
                .abort_input
                .as_mut()
                .context("abort input owner")?
                .after_present(state, &mut self.route, frame)?
            {
                self.phase = Phase::CampaignLeaving;
            }
            return Ok(());
        }
        match self.phase {
            Phase::CampaignLeaving => {
                if state.match_state.scenario_exit.is_some() && !self.observed_exit_cascade {
                    ensure!(
                        state.match_state.scenario_outcome.is_none(),
                        "EXIT entered a House outcome route"
                    );
                    let sim = &state
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("EXIT lost its installed runtime")?
                        .simulation;
                    ensure!(
                        sim.quit_requested()
                            && !sim
                                .pending_command_snapshot()
                                .iter()
                                .any(|command| matches!(
                                    command.payload,
                                    crate::sim::command::Command::ExitMatch
                                )),
                        "exit cascade began before the queued EXIT was consumed"
                    );
                    self.route.push(
                        json!({"frame": frame, "action": "EXIT consumed", "tick": sim.session().tick(),
                        "scenario_exit_present": true, "scenario_outcome_present": false,
                        "quit_requested": sim.quit_requested()}),
                    );
                    self.observed_exit_cascade = true;
                }
                if state.frontend.screen == GameScreen::MainMenu {
                    ensure!(
                        self.observed_exit_cascade,
                        "campaign returned without observing the queued EXIT cascade"
                    );
                    Self::restore_neutral_pointer(
                        &state.renderer.gpu,
                        &mut state.match_state.input,
                    );
                    if rendered == PresentedShell::Headquarters {
                        let cleanup = campaign_abort_cleanup_receipt(
                            &state.frontend,
                            &state.match_state,
                            &state.process_assets,
                        )?;
                        self.route.push(json!({"frame": frame, "action": "abort returned", "page": "headquarters",
                            "tick": cleanup["retained_tick"], "campaign_mission_counter": cleanup["campaign_mission_counter"]}));
                        self.phase = Phase::Settling(SETTLE_FRAMES);
                    }
                }
            }
            _ => bail!("campaign abort route entered an unrelated capture phase"),
        }
        Ok(())
    }

    pub(super) fn ready(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        persistence: &PersistenceState,
    ) -> Result<bool> {
        if matches!(
            self.target,
            MoviesTarget::LoadSavedGame0xB7 {
                check_sidebar: true,
                ..
            }
        ) {
            return Ok(self.phase == Phase::SavedGameButtonsChecked);
        }
        if matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::AbortReturn,
                ..
            }
        ) {
            if self.phase != Phase::Settling(0) {
                return Ok(false);
            }
            ensure!(
                self.observed_campaign_runtime.is_some() && self.observed_exit_cascade,
                "campaign abort return omitted its installed-game/EXIT observations"
            );
            campaign_abort_cleanup_receipt(frontend, match_state, process_assets)?;
            return Ok(true);
        }
        if let Some(restart) = self.restart.as_ref() {
            return restart.ready(platform, renderer, frontend, match_state, persistence);
        }
        if let Some(target) = self.target.campaign_start() {
            if target == CampaignStartTarget::InitialSaved
                && self.phase == Phase::CampaignInitialSaved
            {
                initial_save_receipt(
                    match_state,
                    process_assets,
                    &persistence.repository,
                    &self.restart_save_directory,
                )?;
                return Ok(true);
            }
            if self.phase != Phase::CampaignStarting {
                return Ok(false);
            }
            if let MoviesTarget::CatalogFirstLive(row) = self.target
                && let Some(startup) = crate::app::loading::pump::loading_campaign_startup(frontend)
            {
                let expected = process_assets
                    .client_campaigns()
                    .and_then(|rows| rows.get(row))
                    .context("campaign catalog unavailable during loading")?;
                ensure!(
                    startup.campaign_index() == row
                        && startup.scenario().eq_ignore_ascii_case(&expected.scenario),
                    "loading admitted a different mission than the selected catalog row"
                );
            }
            if let MoviesTarget::CampaignStart { side, .. } = self.target
                && target.explicit_scenario().is_none()
                && let Some(startup) = crate::app::loading::pump::loading_campaign_startup(frontend)
            {
                ensure!(
                    startup
                        .campaign()
                        .id()
                        .eq_ignore_ascii_case(side.campaign_name()),
                    "loading admitted a different campaign than the released emblem"
                );
            }
            return match target {
                CampaignStartTarget::LoadingFirst => {
                    let ready = frontend.screen == GameScreen::Loading
                        && crate::app::loading::pump::next_native_loading_frame(frontend)
                            == Some(crate::app::loading::pump::NextLoadingFrame::First);
                    if ready {
                        ensure!(
                            crate::app::loading::pump::loading_campaign_startup(frontend).is_some(),
                            "first loading frame has no campaign request"
                        );
                    }
                    Ok(ready)
                }
                CampaignStartTarget::FirstLive | CampaignStartTarget::ExplicitFirstLive(_) => {
                    if frontend.screen != GameScreen::InGame {
                        return Ok(false);
                    }
                    ensure!(
                        self.observed_campaign_startup.is_some(),
                        "first live frame was not preceded by ordinary campaign loading"
                    );
                    campaign_runtime_receipt(
                        platform,
                        renderer,
                        &frontend.screen,
                        match_state,
                        persistence,
                    )?;
                    Ok(true)
                }
                CampaignStartTarget::InitialSaved => Ok(false),
                CampaignStartTarget::Opening(_) => {
                    if frontend.screen != GameScreen::InGame {
                        return Ok(false);
                    }
                    self.opening
                        .as_ref()
                        .context("opening capture missing")?
                        .ready(
                            platform,
                            renderer,
                            &frontend.screen,
                            match_state,
                            persistence,
                        )
                }
                CampaignStartTarget::AbortReturn => unreachable!("handled above"),

                CampaignStartTarget::Restart(_) => Ok(false),
            };
        }
        if self.phase != Phase::Settling(0) {
            return Ok(false);
        }

        let heading_settled = match self.target {
            MoviesTarget::Mods {
                press: ModsPress::Use | ModsPress::Check | ModsPress::New | ModsPress::Import,
            } => true,
            MoviesTarget::Mods {
                press: ModsPress::Nothing,
            } => {
                frontend.shell_page_title.is_terminal() && frontend.shell_status_line.is_terminal()
            }
            MoviesTarget::Campaign0x94 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::Options0xD5 {
                entry_tick: Some(_),
                ..
            } => true,
            MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: None, ..
            }
            | MoviesTarget::Options0xD5 {
                entry_tick: None, ..
            }
            | MoviesTarget::List0x129
            | MoviesTarget::List0x129Selected
            | MoviesTarget::FullList { .. }
            | MoviesTarget::CampaignBack
            | MoviesTarget::Keyboard0xA3 { .. }
            | MoviesTarget::Campaign0x94 {
                entry_tick: None, ..
            }
            | MoviesTarget::Credits { .. }
            | MoviesTarget::Page0x101
            | MoviesTarget::CampaignStart { .. }
            | MoviesTarget::CatalogFirstLive(_)
            | MoviesTarget::SneakPeek { .. }
            | MoviesTarget::ExitConfirm
            | MoviesTarget::SlideOut { .. }
            | MoviesTarget::ListBackFirstFrame
            | MoviesTarget::NetworkBounce => true,
        };
        if !heading_settled {
            return Ok(false);
        }
        let expected = match self.target {
            MoviesTarget::Page0x101 => frontend.shell_route == ShellRoute::MoviesAndCredits,
            MoviesTarget::Keyboard0xA3 { list } => (frontend.keyboard_dialog.as_ref())
                .is_some_and(|dialog| dialog.category_open() == list),
            MoviesTarget::Mods { press } => {
                frontend.shell_route == ShellRoute::Mods
                    && frontend.mods.page.is_some()
                    && frontend.shell_message_box.is_some() == (press != ModsPress::Nothing)
            }
            MoviesTarget::List0x129
            | MoviesTarget::List0x129Selected
            | MoviesTarget::FullList { .. } => {
                frontend.shell_route == ShellRoute::MovieList && frontend.movie_list.is_some()
            }
            MoviesTarget::Credits { .. } => frontend.credits_roll.is_some(),
            MoviesTarget::SneakPeek { .. } => frontend.fullscreen_movie.is_some(),
            MoviesTarget::Campaign0x94 { entry_tick, .. } => {
                frontend.shell_route == ShellRoute::Campaign
                    && frontend.campaign.is_some()
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .shell_first_paint_slide
                            .as_ref()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::LoadSavedGame0xB7 { entry_tick, .. } => {
                frontend.shell_route == ShellRoute::LoadSavedGame
                    && frontend.load_saved_game.is_some()
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .shell_first_paint_slide
                            .as_ref()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::Options0xD5 {
                entry_tick,
                category,
                ..
            } => {
                frontend
                    .options_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.category() == category)
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .shell_first_paint_slide
                            .as_ref()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::ExitConfirm
            | MoviesTarget::NetworkBounce
            | MoviesTarget::SlideOut { .. }
            | MoviesTarget::ListBackFirstFrame => unreachable!("retired at headquarters"),
            MoviesTarget::CampaignStart { .. } | MoviesTarget::CatalogFirstLive(_) => {
                unreachable!("handled above")
            }
            MoviesTarget::CampaignBack => {
                frontend.screen == GameScreen::MainMenu
                    && frontend.shell_route == ShellRoute::MainMenu
                    && frontend.campaign.is_none()
                    && frontend.loading_session.is_none()
                    && frontend.shell_exit.is_none()
            }
        };
        ensure!(expected, "movies capture route changed before readback");
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &Option<SfxPlayer>,
        persistence: &PersistenceState,
    ) -> Result<Value> {
        let mut manifest = json!({
            "schema_version": "jimao.movies-shell-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "parity_certification": "NONE", "presenter_domain": "final-swapchain-after-rgb565",
            "surface": {"width": request.width, "height": request.height, "format": format!("{format:?}"),
                "pixel_layout": "BGRA8", "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y, "policy": "software-composited"},
            "route": self.route, "capture_frame": frame,
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        });
        if self.target.captures_client_catalog(process_assets) {
            let policy = if platform.os_cursor_visible == Some(true) {
                "system-cursor-outside-readback"
            } else if crate::app::state::use_software_cursor(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            ) && match_state.input.cursor_visibility.is_visible()
            {
                "software-composited"
            } else {
                "hidden"
            };
            let (x, y) = match_state.input.cursor_px();
            manifest["cursor"] = json!({"x": x, "y": y, "policy": policy});
        }
        if let Some(target) = self.target.campaign_start() {
            let startup = crate::app::loading::pump::loading_campaign_startup(frontend)
                .map(campaign_startup_receipt)
                .or_else(|| self.observed_campaign_startup.clone())
                .context("campaign startup receipt missing at readback")?;
            let map_source = match target {
                CampaignStartTarget::LoadingFirst => {
                    crate::app::loading::pump::loading_map_source(frontend)
                }
                CampaignStartTarget::FirstLive
                | CampaignStartTarget::InitialSaved
                | CampaignStartTarget::ExplicitFirstLive(_)
                | CampaignStartTarget::AbortReturn
                | CampaignStartTarget::Opening(_)
                | CampaignStartTarget::Restart(_) => match_state.loaded_map_source.as_ref(),
            }
            .context("campaign selected map source missing at readback")?;

            ensure!(
                matches!(
                    map_source,
                    crate::map::source::LoadedMapSource::Loose { .. }
                        | crate::map::source::LoadedMapSource::Mix { .. }
                ),
                "campaign capture must retain the selected retail map bytes"
            );
            manifest["schema_version"] = json!("jimao.campaign-start-capture.v1");
            manifest["startup"] = startup;
            manifest["map_admission"] = json!("prepared");
            manifest["selected_map_source"] = serde_json::to_value(map_source)?;
            manifest["process_source_ini_hashes"] = process_source_ini_hashes(process_assets)?;
            manifest["checkpoint_phase"] = json!(match target {
                CampaignStartTarget::LoadingFirst => "loading-first-frame",
                CampaignStartTarget::FirstLive => "first-live-frame",
                CampaignStartTarget::InitialSaved => "initial-save",
                CampaignStartTarget::ExplicitFirstLive(_) => "explicit-first-live-frame",
                CampaignStartTarget::AbortReturn => "abort-return",
                CampaignStartTarget::Opening(target) => target.phase(),
                CampaignStartTarget::Restart(RestartTarget::AbortShown) => "abort-restart-shown",
                CampaignStartTarget::Restart(RestartTarget::AbortRestarted) => "abort-restarted",
                CampaignStartTarget::Restart(RestartTarget::DefeatPrompt) => "defeat-replay-prompt",
                CampaignStartTarget::Restart(RestartTarget::DefeatReplayed) => "defeat-replayed",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturned) => "defeat-returned",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedEnter) =>
                    "defeat-returned-enter",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedNumpadEnter) =>
                    "defeat-returned-numpad-enter",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedEscape) =>
                    "defeat-returned-escape",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedRepeatedEnter) =>
                    "defeat-returned-repeated-enter",
                CampaignStartTarget::Restart(RestartTarget::Restate) => "restate",
                CampaignStartTarget::Restart(RestartTarget::ObjectiveExpiry) =>
                    "objective-expired-after-menu",
                CampaignStartTarget::Restart(RestartTarget::SavedVictory) =>
                    "saved-victory-next-mission",
                CampaignStartTarget::Restart(RestartTarget::AlternateHomeVictory) =>
                    "alternate-home-victory-next-mission",
                CampaignStartTarget::Restart(RestartTarget::InheritedTimerVictory) =>
                    "inherited-timer-victory-next-mission",
                CampaignStartTarget::Restart(RestartTarget::MapSelectFailurePrompt) =>
                    "mapsel-failure-prompt",
                CampaignStartTarget::Restart(RestartTarget::MapSelectFailureReplayed) =>
                    "mapsel-failure-replayed",
                CampaignStartTarget::Restart(RestartTarget::MapSelectFailureEscape) =>
                    "mapsel-failure-escape",
                CampaignStartTarget::Restart(RestartTarget::SavedAbortRestarted) =>
                    "saved-abort-restarted",
                CampaignStartTarget::Restart(RestartTarget::MenuDefeatReplayed) =>
                    "menu-defeat-replayed",
            });
            manifest["runtime"] = match target {
                CampaignStartTarget::LoadingFirst => Value::Null,
                CampaignStartTarget::FirstLive | CampaignStartTarget::ExplicitFirstLive(_) => {
                    campaign_runtime_receipt(
                        platform,
                        renderer,
                        &frontend.screen,
                        match_state,
                        persistence,
                    )?
                }
                CampaignStartTarget::InitialSaved => installed_campaign_runtime_receipt(
                    platform,
                    renderer,
                    &frontend.screen,
                    match_state,
                    persistence,
                )?,
                CampaignStartTarget::AbortReturn | CampaignStartTarget::Restart(_) => self
                    .observed_campaign_runtime
                    .clone()
                    .context("campaign route has no first-live runtime observation")?,
                CampaignStartTarget::Opening(_) => installed_campaign_runtime_receipt(
                    platform,
                    renderer,
                    &frontend.screen,
                    match_state,
                    persistence,
                )?,
            };
            if matches!(target, CampaignStartTarget::Restart(target) if target.next_scenario().is_some())
            {
                manifest["startup"] = campaign_startup_receipt(
                    match_state
                        .startup
                        .installed_campaign()
                        .context("continued mission has no campaign admission")?,
                );
                manifest["runtime"] = campaign_runtime_receipt(
                    platform,
                    renderer,
                    &frontend.screen,
                    match_state,
                    persistence,
                )?;
            }
            if target == CampaignStartTarget::AbortReturn {
                manifest["runtime_observation"] = json!("first-live-frame-before-Escape-press");
                manifest["cleanup"] =
                    campaign_abort_cleanup_receipt(frontend, match_state, process_assets)?;
            }
            if target == CampaignStartTarget::InitialSaved {
                manifest["initial_save"] = initial_save_receipt(
                    match_state,
                    process_assets,
                    &persistence.repository,
                    &self.restart_save_directory,
                )?;
            }
            manifest["coverage"] = json!({
                "loading_readback": "first presented loading screen only; later synchronous milestones are not captured",
                "first_live": "first InGame draw before any simulation tick",
                "mission_opening_1308": "unresolved; this receipt does not certify scripted mission opening",
            });
            if let Some(opening) = &self.opening {
                manifest["opening"] = opening.receipt(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                )?;
                manifest["coverage"]["first_live"] =
                    json!("tick-zero installation observed before exact production steps");
                manifest["coverage"]["mission_opening_1308"] = json!(
                    "selected SOV01 checkpoint after ordinary loading; app/render integration only, not a native whole-scene parity certificate"
                );
                manifest["coverage"]["audio"] = json!(
                    "ordinary audio owners serviced; hardware audio timing and waveform are not captured"
                );
            }
            if target == CampaignStartTarget::AbortReturn {
                manifest["coverage"]["abort_audio"] =
                    json!("ordinary exit cascade observed; device audio output is not captured");
                manifest["coverage"]["campaign_b6_restart"] =
                    json!("selected Leave path only; Restart has its own targets");
            }
            if let Some(restart) = &self.restart {
                manifest["restart"] = restart.receipt();
            }
        } else if self.target == MoviesTarget::CampaignBack {
            manifest["schema_version"] = json!("jimao.campaign-start-capture.v1");
            manifest["checkpoint_phase"] = json!("campaign-back-return");
            manifest["shell_return"] = json!({"screen": format!("{:?}", frontend.screen),
                "route": format!("{:?}", frontend.shell_route),
                "campaign_page_present": frontend.campaign.is_some(),
                "loading_session_present": frontend.loading_session.is_some()});
        }
        Ok(manifest)
    }

    pub(super) fn owns_simulation_steps(&self, screen: &GameScreen) -> bool {
        if let Some(restart) = self.restart.as_ref() {
            return restart.owns_simulation_steps(screen);
        }
        if matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::Opening(opening::OpeningTarget::RealtimeUnlocked),
                ..
            }
        ) {
            return false;
        }

        matches!(
            self.target,
            MoviesTarget::CatalogFirstLive(_)
                | MoviesTarget::CampaignStart {
                    target: CampaignStartTarget::FirstLive
                        | CampaignStartTarget::InitialSaved
                        | CampaignStartTarget::ExplicitFirstLive(_)
                        | CampaignStartTarget::AbortReturn
                        | CampaignStartTarget::Opening(_)
                        | CampaignStartTarget::Restart(_),
                    ..
                }
        ) && matches!(
            self.phase,
            Phase::CampaignStarting | Phase::CampaignInitialSaved
        ) && *screen == GameScreen::InGame
    }
}

fn check_loaded_sidebar_buttons(state: &mut AppState) -> Result<InGameMenuState> {
    use crate::app::match_runtime::session::SessionMode;
    use winit::event::{ElementState, MouseButton};

    let mode = state.match_state.session_mode();
    let first_dialog = if mode == SessionMode::Campaign {
        InGameMenuState::MissionBriefing
    } else {
        InGameMenuState::Diplomacy
    };
    let expected = [first_dialog, InGameMenuState::Menu];
    let mut opened = [InGameMenuState::Closed; 2];
    for (index, dialog) in opened.iter_mut().enumerate() {
        let view = crate::app::presentation::sidebar_render::current_sidebar_view(
            &state.match_state.match_presentation,
        )
        .context("loaded match has no sidebar view")?;
        let rect = crate::app::state::sidebar_frame(
            &state.platform,
            &state.persistence,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state.match_presentation.sidebar_layout_spec,
        )
        .rect_to_frame(view.top_buttons[index].rect);
        state.match_state.input.cursor_x = rect.x + rect.w / 2.0;
        state.match_state.input.cursor_y = rect.y + rect.h / 2.0;
        for edge in [ElementState::Pressed, ElementState::Released] {
            crate::app::input::dispatch::handle_mouse_input(state, MouseButton::Left, edge);
        }

        if index == 1 && !state.match_state.paused() {
            crate::app::match_runtime::sim_tick::advance_in_game_runtime_exact_step(state)?;
        }
        *dialog = state.match_state.match_presentation.in_game_menu;
        App::enter_in_game_menu_state(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            InGameMenuState::Closed,
        );
    }
    ensure!(
        opened == expected,
        "loaded {mode:?} sidebar clicks opened {opened:?}; expected {expected:?}"
    );
    Ok(opened[0])
}

fn set_window_pointer_to_rect_center(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    rect: crate::ui::shell::geom::RectPx,
) -> [i32; 2] {
    let point = [rect.x + rect.w / 2, rect.y + rect.h / 2];
    input.cursor_x =
        point[0] as f32 * renderer.render_width(screen) as f32 / renderer.gpu.config.width as f32;
    input.cursor_y =
        point[1] as f32 * renderer.render_height(screen) as f32 / renderer.gpu.config.height as f32;
    point
}

pub(super) fn press_in_game(
    state: &mut AppState,
    rect: crate::ui::shell::geom::RectPx,
) -> [i32; 2] {
    let point = set_window_pointer_to_rect_center(
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state.input,
        rect,
    );
    crate::app::input::dispatch::handle_cursor_moved_in_game(state);
    crate::app::input::dispatch::handle_mouse_input(
        state,
        winit::event::MouseButton::Left,
        winit::event::ElementState::Pressed,
    );
    point
}

pub(super) fn click_in_game(
    state: &mut AppState,
    rect: crate::ui::shell::geom::RectPx,
) -> [i32; 2] {
    let point = press_in_game(state, rect);
    crate::app::input::dispatch::handle_mouse_input(
        state,
        winit::event::MouseButton::Left,
        winit::event::ElementState::Released,
    );
    point
}

fn campaign_startup_receipt(
    startup: &crate::app::match_bootstrap::PreparedCampaignStartup,
) -> Value {
    let campaign = startup.campaign();
    json!({
        "campaign": {"id": campaign.id(), "index": startup.campaign_index(), "cd": campaign.cd(),
            "scenario": campaign.scenario(), "final_movie": campaign.final_movie()},
        "scenario": startup.scenario(),
        "difficulty": startup.difficulty(),
        "seed": {"value": startup.seed.value, "source": format!("{:?}", startup.seed.source),
            "seed_authority_certifying": startup.seed.seed_authority_certifying},
    })
}

fn process_source_ini_hashes(process_assets: &ProcessAssets) -> Result<Value> {
    let owner = process_assets
        .native_rules()
        .context("campaign has no process Rules owner")?;
    Ok(
        json!({"domain": "IniFile.content_hash parsed cache; not retail byte SHA256",
        "sources": owner.selected_source_ini_hashes().map(|(name, hash)| json!({
            "name": name, "parsed_cache_hash": hash.map(|value| format!("{value:016x}")),
        }))}),
    )
}

fn campaign_abort_cleanup_receipt(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
) -> Result<Value> {
    ensure!(
        frontend.screen == GameScreen::MainMenu && frontend.shell_route == ShellRoute::MainMenu,
        "campaign abort did not return to the ordinary main menu"
    );
    ensure!(
        frontend.loading_session.is_none()
            && crate::app::loading::pump::loading_campaign_startup(frontend).is_none()
            && match_state.startup.startup().is_none()
            && match_state.startup.receipt().is_none()
            && !match_state.startup.campaign_installed()
            && !process_assets.is_leased()
            && process_assets.is_available(),
        "campaign abort retained an active startup or loading asset lease"
    );
    ensure!(
        frontend.campaign.is_none()
            && frontend.fullscreen_movie.is_none()
            && match_state.scenario_exit.is_none()
            && match_state.scenario_outcome.is_none()
            && match_state.match_presentation.in_game_menu
                == crate::ui::pause_menu::InGameMenuState::Closed,
        "campaign abort retained a modal/movie/outcome transition"
    );
    let sim = &match_state
        .sim_runtime
        .runtime()
        .context("ordinary return unexpectedly discarded the retained campaign runtime")?
        .simulation;
    let mission_counter = sim
        .session()
        .campaign_mission_counter()
        .context("retained runtime lost campaign state")?;
    let pending_exit_commands = sim
        .pending_command_snapshot()
        .iter()
        .filter(|command| matches!(command.payload, crate::sim::command::Command::ExitMatch))
        .count();
    ensure!(
        mission_counter == 1
            && sim.quit_requested()
            && pending_exit_commands == 0
            && !sim.session().started(),
        "campaign return did not consume EXIT/reset the retained Session counter/retire started"
    );
    Ok(json!({
        "screen": format!("{:?}", frontend.screen), "route": format!("{:?}", frontend.shell_route),
        "loading_session_present": frontend.loading_session.is_some(),
        "loading_campaign_startup_present": crate::app::loading::pump::loading_campaign_startup(frontend).is_some(),
        "accepted_match_startup_present": match_state.startup.startup().is_some(),
        "match_startup_receipt_present": match_state.startup.receipt().is_some(),
        "campaign_installation_present": match_state.startup.campaign_installed(),
        "asset_manager_leased": process_assets.is_leased(), "asset_manager_available": process_assets.is_available(),
        "campaign_page_present": frontend.campaign.is_some(), "fullscreen_movie_present": frontend.fullscreen_movie.is_some(),
        "scenario_exit_present": match_state.scenario_exit.is_some(), "scenario_outcome_present": match_state.scenario_outcome.is_some(),
        "in_game_menu": format!("{:?}", match_state.match_presentation.in_game_menu),
        "retained_runtime_present": match_state.sim_runtime.is_installed(), "retained_tick": sim.session().tick(),
        "retained_quit_requested": sim.quit_requested(),
        "retained_scenario_started": sim.session().started(),
        "campaign_mission_counter": mission_counter, "pending_exit_commands": pending_exit_commands,
    }))
}

fn campaign_runtime_receipt(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Result<Value> {
    ensure!(
        match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.session().tick() == 0),
        "first live capture passed simulation tick zero"
    );
    installed_campaign_runtime_receipt(platform, renderer, screen, match_state, persistence)
}

fn initial_save_receipt(
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    repository: &SaveRepository,
    directory: &Path,
) -> Result<Value> {
    let runtime = match_state
        .sim_runtime
        .runtime()
        .context("initial save has no world")?;
    ensure!(
        runtime.simulation.session().tick() == 1,
        "initial save capture passed its first Logic step"
    );
    let entries = repository.browser_entries();
    ensure!(
        entries.len() == 1,
        "initial save capture expected one automatic file, got {}",
        entries.len()
    );
    let entry = &entries[0].0;
    ensure!(
        entry.path.parent() == Some(directory),
        "initial save escaped capture directory"
    );
    ensure!(
        entry.header.tick == 0,
        "automatic save was written after Logic"
    );
    let saved =
        crate::sim::snapshot::GameSnapshot::load_with_resources(&repository.read(&entry.path)?)?;
    ensure!(
        saved.session().game_options().game_speed == 2,
        "automatic save preceded the Options input"
    );
    let pending_speed = saved.has_pending_game_speed_input();
    ensure!(
        !pending_speed,
        "automatic save retained already-consumed Options input"
    );
    let browser = App::open_saved_game_rows(
        match_state,
        process_assets,
        repository,
        crate::ui::skirmish_shell::SavedSeedMode::Save,
        8,
        None,
    );
    ensure!(
        browser
            .selected_entry()
            .is_some_and(|row| row.file_name.is_none()),
        "Save did not select its new slot"
    );
    Ok(json!({
        "filename": entry.path.file_name().unwrap().to_string_lossy(),
        "description": entry.header.description, "tick": entry.header.tick,
        "map_name": entry.header.map_name,
        "game_speed": saved.session().game_options().game_speed,
        "pending_speed_input": pending_speed,
        "new_save_description": browser.edit().display_text(),
        "observation": "ordinary save browser model; dialog not opened",
    }))
}

fn installed_campaign_runtime_receipt(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Result<Value> {
    let runtime = match_state
        .sim_runtime
        .runtime()
        .context("first live frame has no runtime")?;
    let sim = &runtime.simulation;
    ensure!(
        !sim.session().game_mode_nonzero(),
        "campaign capture admitted a multiplayer session"
    );
    let mission_counter = sim
        .session()
        .campaign_mission_counter()
        .context("runtime has no campaign mission counter")?;
    let (player_difficulty, computer_difficulty) = sim
        .session()
        .campaign_house_difficulties()
        .context("runtime has no campaign difficulty rows")?;
    let current = sim
        .session()
        .current_house()
        .context("campaign has no current House")?;
    let current_house = sim
        .houses()
        .get(&current)
        .context("current House is not in the live roster")?;
    let current_native_id = current_house
        .native_unique_id()
        .context("current House has no native identity")?;
    let roster = sim.houses().order().iter().map(|id| {
        let house = sim.houses().get(id).context("registered House missing from live roster")?;
        let native_id = house.native_unique_id().context("registered House has no native identity")?;
        let team_timer = house.team_creation().timer();
        let attack_timer = house.native_attack_timer().map(|(timer, value)| json!({
            "start_frame": timer.start_frame(), "duration": timer.duration(), "value": value}));
        Ok(json!({"name": sim.interner().resolve(*id), "native_unique_id": native_id,
            "house_type": sim.interner().resolve(house.house_type_id()),
            "country": house.country().map(|country| sim.interner().resolve(country)),
            "side_index": house.side_index(), "is_human": house.is_human(),
            "player_control": house.player_control(), "difficulty": house.difficulty() as i32,
            "credits": house.economy().credits(), "scenario_credits": house.economy().scenario_credits(),
            "tech_level": house.tech_level(), "authored_iq": house.authored_iq(), "current_iq": house.current_iq(),
            "authored_edge": house.authored_edge(), "scenario_team_ratios": house.scenario_team_ratios(),
            "scalar_difficulty_bits": house.scalar_difficulty_biases().map(|value| format!("{:016x}", value.bits())),
            "attack_timer": attack_timer,
            "team_creation": {"ratio": house.team_creation().ratio(),
                "start_frame": team_timer.start_frame(), "duration": team_timer.duration()},
        }))
    }).collect::<Result<Vec<_>>>()?;
    let flags = sim.retained_campaign_special_flags();
    let rng = sim.rng_state();
    let rng_receipt = |stream: &crate::sim::rng::SimRngLogicalState| {
        json!({
            "disabled": stream.disabled, "index_a": stream.index_a, "index_b": stream.index_b,
            "words": &stream.words[..],
        })
    };
    let rules = &runtime.resources.rules;
    let player_buildings: Vec<_> = sim.entities().iter_sorted().filter_map(|(id, entity)| {
        (entity.owner() == current && entity.category() == crate::map::entities::EntityCategory::Structure)
            .then(|| json!({
                "id": id, "type": sim.interner().resolve(entity.type_ref()),
                "cell": [entity.position.rx(), entity.position.ry()],
                "in_playfield": entity.in_playfield(),
                "discovered": entity.seldom.discovery.discovered_by_current_house(),
                "opened": entity.building_art.actually_placed(),
                "ready": entity.building_ready_latch(),
                "mission": entity.mission.current().raw(), "queued": entity.mission.queued().raw(),
            }))
    }).collect();
    Ok(json!({
        "tick": sim.session().tick(), "binary_frame": sim.session().binary_frame(),
        "scenario_started": sim.session().started(),
        "startup_admission": {"accepted_rust_l0": match_state.startup.accepted().is_some(),
            "campaign_installation": match_state.startup.campaign_installed(),
            "saved_world_restored": match_state.startup.restored()},
        "seed": sim.session().seed(), "map_name": sim.session().map_name(), "theater": sim.session().theater(),
        "game_mode_nonzero": sim.session().game_mode_nonzero(), "campaign_mission_counter": mission_counter,
        "destinations": {"next": match_state.map_basic.next_scenario,
            "alternate": match_state.map_basic.alt_next_scenario},
        "campaign_difficulty_rows": {"player": player_difficulty as i32, "computer": computer_difficulty as i32},
        "current_house": {"name": sim.interner().resolve(current), "native_unique_id": current_native_id},
        "fog": {"enabled": sim.session().game_options().fog_of_war,
            "shroud_growth": {"enabled": rules.general.shroud_grow,
                "interval": rules.general.shroud_growth_interval_frames(),
                "start": sim.session().shroud_growth_timer().start_frame(),
                "duration": sim.session().shroud_growth_timer().duration()},
            "regrow_timer": {"start": sim.session().fog_regrow_timer().start_frame(),
                "duration": sim.session().fog_regrow_timer().duration()},
            "snapshots": sim.fog().fogged_objects().values().filter_map(|record| {
                let drawing = record.drawing.as_ref()?;
                Some(json!({"id": record.id, "viewer": sim.interner().resolve(record.viewer),
                    "source": record.source_entity_id, "owner": sim.interner().resolve(drawing.owner),
                    "location": drawing.location, "records": drawing.records.iter().map(|row| {
                        json!({"type": sim.interner().resolve(row.type_ref), "frame": row.frame})
                    }).collect::<Vec<_>>()}))
            }).collect::<Vec<_>>()},
        "flags": {"inert": flags.inert, "tiberium_grows": flags.tiberium_grows,
            "tiberium_spreads": flags.tiberium_spreads, "destroyable_bridges": flags.destroyable_bridges,
            "free_radar": sim.session().free_radar(), "ignore_global_ai_triggers": sim.session().ignore_global_ai_triggers()},
        "active_rules": {"source_ini_hash": format!("{:016x}", rules.source_ini_hash()),
            "simulation_config_hash": format!("{:016x}", rules.simulation_config_hash()),
            "domain": "parsed Rules projection and semantic config; not retail byte SHA256"},
        "house_roster": roster,
        "campaign_names": {"name_utf16": match_state.campaign_names.name_units(),
            "ui_name": match_state.campaign_names.ui_name(),
            "save_title_utf16": match_state.campaign_names.save_title_units(),
            "save_title": match_state.campaign_names.save_title()},
        "player_buildings": player_buildings,
        "scalar_difficulty_order": ["Firepower", "Groundspeed", "Airspeed", "Armor", "ROF", "Cost", "BuildTime", "RepairDelay", "BuildDelay"],
        "native_identity_cursor": sim.native_identity_cursor(),
        "rng": {"main": rng_receipt(&rng.main), "scenario": rng_receipt(&rng.scenario), "mapgen": rng_receipt(&rng.mapgen)},
        "camera": {"world_pixel_origin": [match_state.input.camera_x, match_state.input.camera_y],
            "zoom": match_state.input.zoom_level,
            "tactical_centre_cell": crate::app::input::camera::tactical_centre_cell(platform, renderer, screen, match_state, persistence),
            "view_bookmarks": (0..crate::app::input::camera::VIEW_BOOKMARK_SLOTS)
                .map(|slot| match_state.input.view_bookmarks.get(slot)).collect::<Vec<_>>()},
    }))
}
