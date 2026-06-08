use crate::util::time::Instant;

use crate::app::shell_random_map::{RandomMapGenerationJob, RandomMapGenerationRetention};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::ui::game_screen::GameScreen;

pub(crate) struct FrontendState {
    pub(crate) headquarters: super::headquarters::Headquarters,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) jol_gui: Option<Box<crate::app::jol_gui::Lobby>>,

    pub(crate) campaign_speed_control: bool,

    pub(crate) external_launch: bool,
    pub(crate) external_launch_error: Option<String>,

    pub(crate) external_rules_mismatch: Option<crate::app::rules_parts::RulesParts>,

    pub(crate) match_result: Option<crate::app::cncnet::ExternalMatchResult>,


    pub(crate) match_result_at: Option<Instant>,

    pub(crate) external_progress: crate::app::cncnet::ExternalLaunchProgress,

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) graphics_lost: Option<crate::app::system_dialog::GraphicsLost>,

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) browser_exit_pending: bool,

    pub(crate) skirmish_shell_state: crate::ui::skirmish_shell::SkirmishShellState,

    pub(crate) choose_map_last_mode_row: Option<usize>,

    pub(crate) multiplayer_shell_runtime:
        crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    pub(crate) skirmish_shell_chrome:
        Option<crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas>,

    pub(crate) shell_dialog_background: Option<(String, String)>,

    pub(crate) shell_controller: crate::ui::shell::controller::DialogController,

    pub(crate) main_menu_shell_chrome:
        Option<crate::render::main_menu_shell_chrome::MainMenuShellChromeAtlas>,
    pub(crate) main_menu_movie: Option<crate::render::bink_movie::BinkMovieSurface>,
    pub(crate) main_menu_movie_identity:
        Option<crate::app::frontend::main_menu_shell_render::Ra2tsMovieSessionIdentity>,
    pub(crate) main_menu_movie_clock: super::main_menu_shell_render::MenuMovieClock,

    pub(crate) main_menu_shell_error: Option<String>,

    pub(crate) startup_files: crate::app::initialize::StartupFiles,

    pub(crate) status_screen_drawn: bool,

    pub(crate) wide_menus: bool,

    pub(crate) in_game_pictures: crate::render::movie_backdrop::PlayerPictures,

    pub(crate) shell_first_paint_slide:
        Option<crate::app::frontend::shell_transition::ShellFrameWave>,

    pub(crate) shell_slide_active_shell:
        Option<crate::app::frontend::shell_transition::ShellSlideKind>,

    pub(crate) shell_monitor: crate::ui::shell::warning_monitor::WarningMonitor,

    pub(crate) shell_page_title: crate::ui::shell::static_reveal::PresentedKind1Static,

    pub(crate) shell_status_line: crate::ui::shell::static_reveal::PresentedKind1Static,

    pub(crate) panel_statics:
        std::cell::RefCell<crate::app::frontend::menu_page_render::PanelStatics>,


    pub(crate) shell_exit: Option<crate::app::frontend::shell_transition::ShellExit>,

    pub(crate) quit_cascade: Option<crate::app::frontend::quit_cascade::QuitCascade>,

    pub(crate) shell_message_box: Option<ShellMessageBox>,

    pub(crate) options_dialog: Option<crate::ui::main_menu_dialogs::OptionsDialogState>,

    pub(crate) options_reopen_at: Option<crate::ui::main_menu_dialogs::options::Category>,

    pub(crate) keyboard_dialog: Option<crate::ui::shell::keyboard::KeyboardState>,

    pub(crate) movie_list: Option<crate::ui::movies_credits_shell::MovieListState>,

    pub(crate) movie_list_selection: i32,

    pub(crate) fullscreen_movie: Option<crate::app::frontend::fullscreen_movie::FullscreenMovie>,

    pub(crate) asset_import: crate::ui::asset_import::AssetImport,
    #[cfg(windows)]
    pub(in crate::app) game_data_setup: crate::app::game_data_setup::GameDataSetup,

    pub(crate) status_card: crate::app::frontend::status_screen::CardUi,

    pub(crate) credits_roll: Option<crate::app::frontend::credits_roll::CreditsRollSession>,

    pub(crate) campaign: Option<crate::ui::campaign_shell::CampaignShellState>,

    pub(crate) campaign_art: Option<crate::render::main_menu_shell_chrome::CampaignShellArt>,

    pub(crate) native_shell_ui: bool,

    pub(crate) load_saved_game:
        Option<crate::ui::skirmish_shell::SavedSeedBrowserState<std::path::PathBuf>>,

    pub(crate) score_page: Option<crate::ui::score_shell::ScorePage>,

    pub(crate) campaign_score_page: Option<crate::ui::campaign_score_shell::CampaignScorePage>,




    pub(crate) finished_game_count: u32,

    pub(crate) shell_route: crate::app::shell_route::ShellRoute,

    pub(crate) screen: GameScreen,

    pub(crate) scenario_catalog: crate::app::scenario_catalog::ScenarioCatalog,

    pub(crate) skirmish_modes: Vec<crate::skirmish_modes::SkirmishGameMode>,
    pub(crate) loading_session: Option<crate::app::loading::pump::LoadingSession>,

    pub(crate) frontend_main_rng: crate::sim::rng::MainRng,

    pub(crate) startup_rng_seed: u32,

    pub(crate) legacy_crt_rng: crate::util::legacy_crt_rng::LegacyCrtRng,

    pub(crate) next_match_correlation: u64,

    pub(crate) random_map_generation: Option<RandomMapGenerationJob>,

    pub(crate) random_map_retention: RandomMapGenerationRetention,
    pub(crate) skirmish_preview_texture:
        Option<crate::app::frontend::skirmish_shell_render::SkirmishPreviewTexture>,

    pub(crate) preview_zoom: Option<crate::app::frontend::preview_zoom::PreviewZoom>,
    pub(crate) loading_progress: crate::app::loading::pump::LoadingProgressState,

    pub(crate) frontend_rules: Option<crate::rules::ruleset::RuleSet>,

    pub(crate) shell_preview_overlay_registry: Option<std::sync::Arc<OverlayTypeRegistry>>,

    pub(crate) map_library: crate::app::map_library::MapLibrary,

    pub(crate) map_pictures: crate::app::map_picture::MapPictures,

    pub(crate) language_files: crate::i18n::LanguageFileWatch,

    pub(crate) mods: crate::app::mods::Mods,

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) updater: crate::app::updater::Updater,
}

impl FrontendState {

    pub(crate) fn main_menu_dialog_open(&self) -> bool {
        self.shell_message_box.is_some()
            || self.options_dialog.is_some()
            || self.keyboard_dialog.is_some()
    }
}

#[derive(Debug)]
pub(crate) struct ShellMessageBox {
    pub(crate) shell_box: crate::ui::shell::modal::ShellBox,
    pub(crate) purpose: ShellMessageBoxPurpose,
}

impl ShellMessageBox {

    pub(crate) fn keeps_page(&self) -> bool {
        matches!(
            self.purpose,
            ShellMessageBoxPurpose::ShellMenu(_)
                | ShellMessageBoxPurpose::ModRestart(_)
                | ShellMessageBoxPurpose::ModFiles(_)
                | ShellMessageBoxPurpose::ModMade(_)
        ) || self.is_mod_import()
            || self.is_android_mods_box()
    }

    fn is_android_mods_box(&self) -> bool {
        #[cfg(target_os = "android")]
        return matches!(
            self.purpose,
            ShellMessageBoxPurpose::ModNotice | ShellMessageBoxPurpose::ModDelete(_)
        );
        #[cfg(not(target_os = "android"))]
        false
    }

    pub(crate) fn is_mod_import(&self) -> bool {
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        return matches!(
            self.purpose,
            ShellMessageBoxPurpose::ModImport(_) | ShellMessageBoxPurpose::ModAddChoice(_)
        );
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        false
    }

    pub(crate) fn menu_settings(
        &self,
    ) -> Option<&crate::ui::main_menu_dialogs::OptionsDialogState> {
        match &self.purpose {
            ShellMessageBoxPurpose::ShellMenu(settings) => Some(settings),
            _ => None,
        }
    }

    pub(crate) fn menu_settings_mut(
        &mut self,
    ) -> Option<&mut crate::ui::main_menu_dialogs::OptionsDialogState> {
        match &mut self.purpose {
            ShellMessageBoxPurpose::ShellMenu(settings) => Some(settings),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(crate) enum ShellMessageBoxPurpose {

    ShellMenu(Box<crate::ui::main_menu_dialogs::OptionsDialogState>),
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    JolGui,
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    JolWebConnecting,

    CampaignReplay(Option<Box<crate::app::match_bootstrap::PreparedCampaignStartup>>),

    CampaignVictory(Box<crate::app::campaign_victory::CampaignVictory>),

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateOffer(crate::app::updater::notes::ReleaseNotes),

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateProgress,

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateCheck,

    Notice,

    ModRestart(Option<String>),

    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModImport(Box<crate::app::shell_mod_import::Dialog>),

    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModAddChoice(String),

    #[cfg(target_os = "android")]
    ModExportChoice(String),

    ModFiles(ModFilesBox),

    #[cfg_attr(target_os = "android", allow(dead_code))]
    ModMade(std::path::PathBuf),

    #[cfg(target_os = "android")]
    ModNotice,

    #[cfg(target_os = "android")]
    ModDelete(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModFilesBox {

    Reading,

    Found,

    Offer,
}
