use std::io;
use std::path::Path;

use crate::app::frontend::startup_options::{RetailStartupOptions, ScreenSize};
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::ui::movies_credits_shell::{MovieCatalog, MovieEntry, MovieProgress};
use crate::util::ini_writer::set_ini_values;

use super::profile_file;

pub(crate) const DEFAULT_SHIFT_QUEUE_COUNT: u32 = 5;
pub(crate) const SHIFT_QUEUE_COUNT_RANGE: std::ops::RangeInclusive<u32> = 1..=30;

const OPTIONS_SECTION: &str = "Options";
const VIDEO_SECTION: &str = "Video";
const AUDIO_SECTION: &str = "Audio";
const JOL_OPTIONS_SECTION: &str = "WOnline";
const NETWORK_SECTION: &str = "Network";

const JIM_SECTION: &str = "JIM";

pub(crate) use crate::ui::main_menu_dialogs::options::GraphicsApi;

const NET_ID_UNITS: usize = 0xC8;

const DISPLAY_CAPACITY: usize = 64;

const AUDIO_OUTPUT_CAPACITY: usize = 256;
const SCREEN_SIZE_UNSET: i32 = -1;
const DEFAULT_SCREEN_WIDTH: i32 = 800;
const DEFAULT_SCREEN_HEIGHT: i32 = 600;
pub(crate) const RETAIL_SHELL_SIZE: ScreenSize = ScreenSize {
    width: 800,
    height: 600,
};

pub(crate) const JIM_LAUNCH_WINDOW_SIZE: ScreenSize = ScreenSize {
    width: 1024,
    height: 768,
};

pub(crate) fn player_launch_window_size(startup_shell_screen: ScreenSize) -> ScreenSize {
    if startup_shell_screen == RETAIL_SHELL_SIZE {
        JIM_LAUNCH_WINDOW_SIZE
    } else {
        startup_shell_screen
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RetailOptionsProfile {

    pub(crate) game_speed: i32,
    pub(crate) difficulty: i32,
    pub(crate) camp_difficulty: i32,
    pub(crate) scroll_method: i32,
    pub(crate) scroll_rate: i32,
    pub(crate) auto_scroll: bool,
    pub(crate) detail_level: i32,
    pub(crate) sidebar_cameo_text: bool,
    pub(crate) unit_action_lines: bool,
    pub(crate) show_hidden: bool,
    pub(crate) tooltips: bool,

    pub(crate) screen_width: i32,
    pub(crate) screen_height: i32,
    pub(crate) stretch_movies: bool,

    pub(crate) allow_hi_res_modes: bool,

    pub(crate) allow_mode_toggle: bool,

    pub(crate) allow_vram_sidebar: bool,

    pub(crate) sound_volume: f32,
    pub(crate) voice_volume: f32,
    pub(crate) score_volume: f32,
    pub(crate) is_score_repeat: bool,
    pub(crate) is_score_shuffle: bool,
    pub(crate) sound_latency: u16,
    pub(crate) in_game_music: bool,

    pub(crate) movie_progress: [MovieProgress; 2],

    pub(crate) network_socket: u16,
    pub(crate) network_card: i32,
    pub(crate) network_destination: String,

    pub(crate) jol_preferences: crate::ui::jol_options::JolPreferences,

    pub(crate) full_screen: bool,

    pub(crate) zoom: crate::ui::main_menu_dialogs::options::Zoom,

    pub(crate) original_shape: bool,

    pub(crate) sidebar: crate::ui::main_menu_dialogs::options::SidebarSize,

    pub(crate) sidebar_columns: crate::ui::main_menu_dialogs::options::SidebarColumns,

    pub(crate) yr_original_style: bool,

    pub(crate) skip_intro: bool,

    pub(crate) show_string_keys: bool,

    pub(crate) mouse_wheel_zoom: bool,

    pub(crate) touch_controls: bool,

    pub(crate) right_click_orders: bool,

    pub(crate) lock_cursor: bool,


    pub(crate) graphics_api: GraphicsApi,

    pub(crate) hd_radar: bool,

    pub(crate) smooth_sidebar: bool,

    pub(crate) smooth_online_menus: bool,

    pub(crate) wide_main_menu: bool,

    pub(crate) skirmish_panel_map: bool,

    pub(crate) vsync: bool,

    pub(crate) render_interpolation: bool,

    pub(crate) high_refresh_rate_in_battle: bool,

    pub(crate) hd_map_previews: bool,

    pub(crate) house_color_strength: u8,

    pub(crate) shift_queue: bool,

    pub(crate) shift_queue_count: u32,

    pub(crate) auto_repair: bool,

    pub(crate) minimap_beacons: bool,

    pub(crate) terrain_deformation: bool,

    pub(crate) skirmish_cheats: bool,

    pub(crate) superweapon_limit: u8,

    pub(crate) autosave_minutes: u8,

    pub(crate) save_compression: bool,

    pub(crate) solo_skirmish: bool,

    pub(crate) movie_subtitle_outline: bool,

    pub(crate) commander_feedback: bool,

    pub(crate) custom_end_game_banner: bool,

    pub(crate) custom_end_game_score: bool,

    pub(crate) custom_end_game_movie: bool,

    pub(crate) health_bars: crate::ui::main_menu_dialogs::options::HealthBarMode,

    pub(crate) ares: crate::util::ares_launch::AresSetting,

    pub(crate) kratos: crate::util::kratos_launch::KratosSetting,

    pub(crate) npatch: crate::util::npatch_launch::NpatchSetting,

    pub(crate) ra2_mode: bool,

    pub(crate) color_vision: crate::ui::main_menu_dialogs::options::ColorVisionMode,

    pub(crate) hd_art_on: bool,

    pub(crate) chat_translation: crate::ui::chat_translation::ChatTranslation,

    pub(crate) language: Option<String>,

    pub(crate) skipped_update: String,

    pub(crate) online_name: String,

    pub(crate) online_locale: i32,

    pub(crate) display: crate::ui::main_menu_dialogs::options::DisplayTarget,

    pub(crate) audio_output: String,

    pub(crate) detailed_eva_text: bool,

    pub(crate) convenience_help: bool,

    pub(crate) building_production_queue: bool,

    pub(crate) compact_super_timers: bool,

    pub(crate) grouped_super_timers: bool,

    pub(crate) superweapon_building_timers: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RetailOptionsLoad {
    pub(crate) retained_profile: RetailOptionsProfile,
    pub(crate) startup_shell_screen: ScreenSize,
}

impl Default for RetailOptionsProfile {
    fn default() -> Self {

        Self {
            game_speed: 3,
            difficulty: 1,

            camp_difficulty: 0,
            scroll_method: 0,
            scroll_rate: 3,
            auto_scroll: true,
            detail_level: 2,
            sidebar_cameo_text: true,
            unit_action_lines: true,
            show_hidden: false,
            tooltips: true,
            screen_width: SCREEN_SIZE_UNSET,
            screen_height: SCREEN_SIZE_UNSET,
            stretch_movies: false,
            allow_hi_res_modes: false,
            allow_mode_toggle: false,
            allow_vram_sidebar: false,
            sound_volume: 0.7,
            voice_volume: 0.7,
            score_volume: 0.4,
            is_score_repeat: false,
            is_score_shuffle: false,
            sound_latency: 9,
            in_game_music: true,
            movie_progress: [MovieProgress::default(); 2],
            network_socket: u16::MAX,
            network_card: 0,
            network_destination: String::new(),
            jol_preferences: Default::default(),
            full_screen: false,
            zoom: crate::ui::main_menu_dialogs::options::Zoom::Auto,
            original_shape: false,
            sidebar: crate::ui::main_menu_dialogs::options::SidebarSize::Normal,
            sidebar_columns: crate::ui::main_menu_dialogs::options::SidebarColumns::default(),
            yr_original_style: false,
            skip_intro: false,
            show_string_keys: false,
            mouse_wheel_zoom: false,
            touch_controls: true,
            right_click_orders: false,
            lock_cursor: false,
            graphics_api: GraphicsApi::Auto,
            hd_radar: false,
            smooth_sidebar: false,
            smooth_online_menus: false,
            wide_main_menu: false,
            skirmish_panel_map: false,
            vsync: true,
            render_interpolation: true,
            high_refresh_rate_in_battle: false,
            hd_map_previews: true,
            house_color_strength: crate::rules::house_colors::STRENGTH_RETAIL,
            shift_queue: false,
            auto_repair: false,
            ra2_mode: false,
            minimap_beacons: false,
            shift_queue_count: DEFAULT_SHIFT_QUEUE_COUNT,
            terrain_deformation: false,
            skirmish_cheats: false,
            superweapon_limit: 0,
            autosave_minutes: 0,
            save_compression: false,
            solo_skirmish: false,
            movie_subtitle_outline: false,
            commander_feedback: true,
            custom_end_game_banner: false,
            custom_end_game_score: false,
            custom_end_game_movie: false,
            health_bars: crate::ui::main_menu_dialogs::options::HealthBarMode::Vanilla,
            ares: crate::util::ares_launch::AresSetting::Auto,
            kratos: crate::util::kratos_launch::KratosSetting::Auto,
            npatch: crate::util::npatch_launch::NpatchSetting::Auto,
            color_vision: crate::ui::main_menu_dialogs::options::ColorVisionMode::Off,
            hd_art_on: false,
            chat_translation: Default::default(),
            language: None,
            skipped_update: String::new(),
            online_name: String::new(),
            online_locale: 0,
            display: crate::ui::main_menu_dialogs::options::DisplayTarget::Auto,
            audio_output: String::new(),
            detailed_eva_text: false,
            convenience_help: false,
            building_production_queue: false,
            compact_super_timers: false,
            grouped_super_timers: false,
            superweapon_building_timers: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormattedProfileSections {
    pub(crate) options: [(&'static str, String); 11],
    pub(crate) video: [(&'static str, String); 3],
    pub(crate) audio: [(&'static str, String); 7],
    pub(crate) network: [(&'static str, String); 4],

    pub(crate) jim: [(&'static str, String); 55],
}

impl RetailOptionsLoad {

    pub(crate) fn without_settings(startup: &RetailStartupOptions) -> Self {
        Self::from_ini_snapshot(startup, None)
    }

    pub(crate) fn from_settings(ra2_dir: &Path, startup: &RetailStartupOptions) -> Self {
        Self::from_settings_with(ra2_dir, startup, |path| {
            crate::util::file_system::read(path)
        })
    }

    fn from_settings_with<Read>(ra2_dir: &Path, startup: &RetailStartupOptions, read: Read) -> Self
    where
        Read: FnOnce(&Path) -> io::Result<Vec<u8>>,
    {
        let path = profile_file::path(ra2_dir);
        let bytes = match read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Self::without_settings(startup);
            }
            Err(error) => {
                log::warn!(
                    "Could not read {} for retail options: {error}",
                    path.display()
                );
                return Self::without_settings(startup);
            }
        };
        let ini = match IniFile::from_bytes(&bytes) {
            Ok(ini) => ini,
            Err(error) => {
                log::warn!(
                    "Could not parse {} for retail options: {error}",
                    path.display()
                );
                return Self::without_settings(startup);
            }
        };
        Self::from_ini_snapshot(startup, Some(&ini))
    }

    fn from_ini_snapshot(startup: &RetailStartupOptions, ini: Option<&IniFile>) -> Self {
        let mut retained_profile = RetailOptionsProfile::from_startup(startup);

        if let Some(ini) = ini {
            retained_profile.apply_startup_video_ini(ini);
        }
        retained_profile.resolve_screen_size();

        let allow_mode_toggle = ini
            .and_then(|ini| ini.section(VIDEO_SECTION))
            .is_some_and(|video| video.read_bool("AllowModeToggle", false));
        let startup_shell_screen = if allow_mode_toggle {
            ScreenSize {
                width: 640,
                height: 480,
            }
        } else {
            RETAIL_SHELL_SIZE
        };

        if let Some(ini) = ini {
            retained_profile.apply_ini(ini);
        }

        Self {
            retained_profile,
            startup_shell_screen,
        }
    }
}

impl RetailOptionsProfile {
    pub(crate) fn unlocked_movies(&self, catalog: MovieCatalog) -> Vec<MovieEntry> {
        catalog.entries(self.movie_progress[catalog as usize])
    }

    pub(crate) fn note_movie_played(&mut self, catalog: MovieCatalog, stem: &str) {
        catalog.note_played(&mut self.movie_progress[catalog as usize], stem);
    }

    pub(crate) fn plays_yr_original_style(&self) -> bool {
        self.yr_original_style && !crate::util::ra2_launch::enabled()
    }

    pub(crate) fn set_score_volume(&mut self, value: f64) {
        self.score_volume = upper_only_volume(value);
    }

    pub(crate) fn from_startup(startup: &RetailStartupOptions) -> Self {
        Self {
            screen_width: startup.screen_width,
            screen_height: startup.screen_height,
            ..Default::default()
        }
    }

    fn apply_startup_video_ini(&mut self, ini: &IniFile) {
        if let Some(video) = ini.section(VIDEO_SECTION) {
            self.screen_width = video.read_int("ScreenWidth", self.screen_width);
            self.screen_height = video.read_int("ScreenHeight", self.screen_height);
        }
    }

    pub(crate) fn apply_ini(&mut self, ini: &IniFile) {

        if let Some(options) = ini.section(OPTIONS_SECTION) {
            self.game_speed = options.read_int("GameSpeed", self.game_speed);
            self.difficulty = options.read_int("Difficulty", self.difficulty).clamp(0, 4);
            self.camp_difficulty = options
                .read_int("CampDifficulty", self.camp_difficulty)
                .clamp(0, 2);
            self.scroll_method = options.read_int("ScrollMethod", self.scroll_method);
            self.scroll_rate = options.read_int("ScrollRate", self.scroll_rate);
            self.auto_scroll = options.read_bool("AutoScroll", self.auto_scroll);
            self.detail_level = options
                .read_int("DetailLevel", self.detail_level)
                .clamp(0, 2);
            self.sidebar_cameo_text =
                options.read_bool("SidebarCameoText", self.sidebar_cameo_text);
            self.unit_action_lines = options.read_bool("UnitActionLines", self.unit_action_lines);
            self.show_hidden = options.read_bool("ShowHidden", self.show_hidden);
            self.tooltips = options.read_bool("ToolTips", self.tooltips);
        }

        if let Some(video) = ini.section(VIDEO_SECTION) {
            self.screen_width = video.read_int("ScreenWidth", self.screen_width);
            self.screen_height = video.read_int("ScreenHeight", self.screen_height);

            self.stretch_movies = video.read_bool("StretchMovies", self.stretch_movies);
            self.allow_hi_res_modes = video.read_bool("AllowHiResModes", self.allow_hi_res_modes);
            self.allow_mode_toggle = video.read_bool("AllowModeToggle", self.allow_mode_toggle);
            self.allow_vram_sidebar = video.read_bool("AllowVRAMSidebar", self.allow_vram_sidebar);
        }

        if let Some(audio) = ini.section(AUDIO_SECTION) {
            self.sound_volume =
                upper_only_volume(audio.read_double("SoundVolume", f64::from(self.sound_volume)));
            self.voice_volume =
                upper_only_volume(audio.read_double("VoiceVolume", f64::from(self.voice_volume)));
            self.set_score_volume(audio.read_double("ScoreVolume", f64::from(self.score_volume)));
            self.is_score_repeat = audio.read_bool("IsScoreRepeat", self.is_score_repeat);
            self.is_score_shuffle = audio.read_bool("IsScoreShuffle", self.is_score_shuffle);
            self.in_game_music = audio.read_bool("InGameMusic", self.in_game_music);

            self.sound_latency =
                audio.read_int("SoundLatency", i32::from(self.sound_latency)) as u16;
        }

        let network = ini.section_or_empty(NETWORK_SECTION);
        let yr = decode_net_id(network, "NetID", MovieCatalog::YurisRevenge);
        let jim = ini.section_or_empty(JIM_SECTION);

        let ra2 = if jim.is_present("RA2MovieProgress") {
            decode_net_id(jim, "RA2MovieProgress", MovieCatalog::RedAlert2)
        } else {
            decode_net_id(network, "NetID", MovieCatalog::RedAlert2)
        };
        self.movie_progress = [yr, ra2];
        self.network_socket = network.read_int("Socket", i32::from(self.network_socket)) as u16;
        self.network_card = network.read_int("NetCard", self.network_card);
        self.network_destination = network.read_string("DestNet", "", 0x40);
        self.jol_preferences = read_jol_preferences(ini.section_or_empty(JOL_OPTIONS_SECTION));

        if let Some(jim) = ini.section(JIM_SECTION) {
            self.full_screen = jim.read_bool("FullScreen", self.full_screen);
            self.zoom = crate::ui::main_menu_dialogs::options::Zoom::from_ini_value(
                jim.read_int("Zoom", self.zoom.ini_value()),
            );
            self.original_shape = jim.read_bool("OriginalShape", self.original_shape);
            self.sidebar = crate::ui::main_menu_dialogs::options::SidebarSize::from_ini_value(
                jim.read_int("Sidebar", self.sidebar.ini_value()),
            );
            self.sidebar_columns =
                crate::ui::main_menu_dialogs::options::SidebarColumns::from_ini_value(
                    jim.read_int("SidebarColumns", self.sidebar_columns.ini_value()),
                );
            self.yr_original_style = jim.read_bool("YROriginalStyle", self.yr_original_style);

            let legacy_skip = jim.read_bool("SkipStartupLogo", self.skip_intro);
            self.skip_intro = jim.read_bool("SkipIntro", legacy_skip);
            self.show_string_keys = jim.read_bool("ShowStringKeys", self.show_string_keys);
            self.mouse_wheel_zoom = jim.read_bool("MouseWheelZoom", self.mouse_wheel_zoom);
            self.touch_controls = jim.read_bool("TouchControls", self.touch_controls);
            self.right_click_orders = jim.read_bool("RightClickOrders", self.right_click_orders);
            self.lock_cursor = jim.read_bool("LockCursor", self.lock_cursor);
            if let Some(value) = jim.read_name("GraphicsAPI", 32) {
                self.graphics_api = GraphicsApi::from_ini_value(value);
            }
            self.hd_radar = jim.read_bool("HdRadar", self.hd_radar);
            self.smooth_sidebar = jim.read_bool("SmoothSidebar", self.smooth_sidebar);
            self.smooth_online_menus =
                jim.read_bool("SmoothOnlineMenus", self.smooth_online_menus);
            self.wide_main_menu = jim.read_bool("WideMainMenu", self.wide_main_menu);
            self.skirmish_panel_map = jim.read_bool("SkirmishPanelMap", self.skirmish_panel_map);
            self.vsync = jim.read_bool("VSync", self.vsync);
            self.render_interpolation =
                jim.read_bool("RenderInterpolation", self.render_interpolation);
            self.high_refresh_rate_in_battle =
                jim.read_bool("HighRefreshRateInBattle", self.high_refresh_rate_in_battle);
            self.hd_map_previews = jim.read_bool("HdMapPreviews", self.hd_map_previews);

            self.house_color_strength = crate::rules::house_colors::clamped_strength(
                jim.read_int("HouseColorStrength", i32::from(self.house_color_strength)),
            );
            self.shift_queue = jim.read_bool("ShiftQueue", self.shift_queue);

            self.shift_queue_count = clamp_shift_queue_count(
                jim.read_int("ShiftQueueCount", self.shift_queue_count as i32),
            );
            self.terrain_deformation =
                jim.read_bool("TerrainDeformation", self.terrain_deformation);
            self.skirmish_cheats = jim.read_bool("SkirmishCheats", self.skirmish_cheats);
            self.superweapon_limit = crate::rules::personal_rules::admitted_superweapon_limit(
                jim.read_int("SuperweaponLimit", i32::from(self.superweapon_limit)),
            );
            self.auto_repair = jim.read_bool("AutoRepair", self.auto_repair);
            self.ra2_mode = jim.read_bool("RA2Mode", self.ra2_mode);
            self.minimap_beacons = jim.read_bool("MinimapBeacons", self.minimap_beacons);
            self.autosave_minutes = jim
                .read_int("AutosaveMinutes", i32::from(self.autosave_minutes))
                .clamp(0, 60) as u8;
            self.save_compression = jim.read_bool("SaveCompression", self.save_compression);
            self.solo_skirmish = jim.read_bool("SoloSkirmish", self.solo_skirmish);
            self.movie_subtitle_outline =
                jim.read_bool("MovieSubtitleOutline", self.movie_subtitle_outline);
            self.commander_feedback = jim.read_bool("CommanderFeedback", self.commander_feedback);
            self.custom_end_game_banner =
                jim.read_bool("CustomEndGameBanner", self.custom_end_game_banner);
            self.custom_end_game_score =
                jim.read_bool("CustomEndGameScore", self.custom_end_game_score);
            self.custom_end_game_movie =
                jim.read_bool("CustomEndGameMovie", self.custom_end_game_movie);
            self.detailed_eva_text = jim.read_bool("DetailedEvaText", self.detailed_eva_text);
            self.convenience_help = jim.read_bool("ConvenienceHelp", self.convenience_help);
            self.building_production_queue =
                jim.read_bool("BuildingProductionQueue", self.building_production_queue);
            self.compact_super_timers =
                jim.read_bool("CompactSuperTimers", self.compact_super_timers);
            self.grouped_super_timers =
                jim.read_bool("GroupedSuperTimers", self.grouped_super_timers);
            self.superweapon_building_timers = jim.read_bool(
                "SuperweaponBuildingTimers",
                self.superweapon_building_timers,
            );

            self.health_bars = crate::ui::main_menu_dialogs::options::HealthBarMode::from_ini_value(
                jim.read_int("HealthBars", self.health_bars.ini_value()),
            );

            self.ares = crate::util::ares_launch::AresSetting::from_ini_text(&jim.read_string(
                "Ares",
                self.ares.ini_value(),
                16,
            ));

            self.kratos = crate::util::kratos_launch::KratosSetting::from_ini_text(
                &jim.read_string("Kratos", self.kratos.ini_value(), 16),
            );

            self.npatch = crate::util::npatch_launch::NpatchSetting::from_ini_text(
                &jim.read_string("NPatch", self.npatch.ini_value(), 16),
            );

            self.color_vision =
                crate::ui::main_menu_dialogs::options::ColorVisionMode::from_ini_value(
                    jim.read_int("ColorVisionMode", self.color_vision.ini_value()),
                );

            self.hd_art_on = jim.read_bool("HdArt", self.hd_art_on);

            if let Some(value) = jim.read_name("TranslateChat", 16) {
                self.chat_translation.language =
                    crate::ui::chat_translation::ChatLanguage::from_target_tag(value);
            }
            self.chat_translation.in_matches =
                jim.read_bool("TranslateMatches", self.chat_translation.in_matches);

            if let Some(value) = jim.read_name("Language", 16) {
                self.language = (!value.is_empty()).then(|| {
                    crate::i18n::interface_language_tag(value)
                        .unwrap_or(crate::i18n::DEFAULT_LANGUAGE)
                        .to_owned()
                });
            }
            if let Some(value) = jim.read_name("SkipUpdate", 16) {
                self.skipped_update = value.to_owned();
            }
            if let Some(value) =
                jim.read_name("OnlineName", crate::ui::jol_account::NAME_LIMIT + 1)
            {
                self.online_name = value.to_owned();
            }
            let locale = jim.read_int("OnlineLocale", self.online_locale);
            if (0..crate::ui::jol_persona::LOCALE_COUNT).contains(&locale) {
                self.online_locale = locale;
            }
            if let Some(value) = jim.read_name("Display", DISPLAY_CAPACITY) {
                self.display =
                    crate::ui::main_menu_dialogs::options::DisplayTarget::from_ini_value(value);
            }
            if let Some(value) = jim.read_name("AudioOutput", AUDIO_OUTPUT_CAPACITY) {
                self.audio_output = value.to_owned();
            }
        }
    }

    fn resolve_screen_size(&mut self) {

        if self.screen_width == SCREEN_SIZE_UNSET || self.screen_height == SCREEN_SIZE_UNSET {
            self.screen_width = DEFAULT_SCREEN_WIDTH;
            self.screen_height = DEFAULT_SCREEN_HEIGHT;
        }
    }

    pub(crate) fn formatted_sections(&self) -> FormattedProfileSections {

        FormattedProfileSections {
            options: [
                ("GameSpeed", self.game_speed.to_string()),
                ("Difficulty", self.difficulty.to_string()),
                ("CampDifficulty", self.camp_difficulty.to_string()),
                ("ScrollMethod", self.scroll_method.to_string()),
                ("ScrollRate", self.scroll_rate.to_string()),
                ("AutoScroll", format_bool(self.auto_scroll).to_string()),
                ("DetailLevel", self.detail_level.to_string()),
                (
                    "SidebarCameoText",
                    format_bool(self.sidebar_cameo_text).to_string(),
                ),
                (
                    "UnitActionLines",
                    format_bool(self.unit_action_lines).to_string(),
                ),
                ("ShowHidden", format_bool(self.show_hidden).to_string()),
                ("ToolTips", format_bool(self.tooltips).to_string()),
            ],
            video: [
                ("ScreenWidth", self.screen_width.to_string()),
                ("ScreenHeight", self.screen_height.to_string()),
                (
                    "StretchMovies",
                    format_bool(self.stretch_movies).to_string(),
                ),
            ],
            audio: [
                ("SoundVolume", format!("{:.6}", self.sound_volume)),
                ("VoiceVolume", format!("{:.6}", self.voice_volume)),
                ("ScoreVolume", format!("{:.6}", self.score_volume)),
                (
                    "IsScoreRepeat",
                    format_bool(self.is_score_repeat).to_string(),
                ),
                (
                    "IsScoreShuffle",
                    format_bool(self.is_score_shuffle).to_string(),
                ),
                ("SoundLatency", self.sound_latency.to_string()),
                ("InGameMusic", format_bool(self.in_game_music).to_string()),
            ],
            network: [
                ("Socket", self.network_socket.to_string()),
                ("NetCard", self.network_card.to_string()),
                ("DestNet", self.network_destination.clone()),
                (
                    "NetID",
                    encode_net_id(self.movie_progress[MovieCatalog::YurisRevenge as usize]),
                ),
            ],
            jim: [
                ("FullScreen", format_bool(self.full_screen).to_string()),
                ("Zoom", self.zoom.ini_value().to_string()),
                (
                    "OriginalShape",
                    format_bool(self.original_shape).to_string(),
                ),
                ("Sidebar", self.sidebar.ini_value().to_string()),
                (
                    "SidebarColumns",
                    self.sidebar_columns.ini_value().to_string(),
                ),
                (
                    "YROriginalStyle",
                    format_bool(self.yr_original_style).to_string(),
                ),
                ("SkipIntro", format_bool(self.skip_intro).to_string()),
                ("ShiftQueue", format_bool(self.shift_queue).to_string()),
                ("ShiftQueueCount", self.shift_queue_count.to_string()),
                ("SoloSkirmish", format_bool(self.solo_skirmish).to_string()),
                (
                    "MovieSubtitleOutline",
                    format_bool(self.movie_subtitle_outline).to_string(),
                ),
                ("AutosaveMinutes", self.autosave_minutes.to_string()),
                (
                    "SaveCompression",
                    format_bool(self.save_compression).to_string(),
                ),
                (
                    "CommanderFeedback",
                    format_bool(self.commander_feedback).to_string(),
                ),
                (
                    "CustomEndGameBanner",
                    format_bool(self.custom_end_game_banner).to_string(),
                ),
                (
                    "CustomEndGameScore",
                    format_bool(self.custom_end_game_score).to_string(),
                ),
                (
                    "CustomEndGameMovie",
                    format_bool(self.custom_end_game_movie).to_string(),
                ),
                (
                    "MouseWheelZoom",
                    format_bool(self.mouse_wheel_zoom).to_string(),
                ),
                (
                    "TouchControls",
                    format_bool(self.touch_controls).to_string(),
                ),
                (
                    "RightClickOrders",
                    format_bool(self.right_click_orders).to_string(),
                ),
                ("HouseColorStrength", self.house_color_strength.to_string()),
                ("Display", self.display.ini_value().to_owned()),
                ("AudioOutput", self.audio_output.clone()),
                ("LockCursor", format_bool(self.lock_cursor).to_string()),
                ("GraphicsAPI", self.graphics_api.ini_value().to_owned()),
                ("HealthBars", self.health_bars.ini_value().to_string()),
                ("Ares", self.ares.ini_value().to_string()),
                ("Kratos", self.kratos.ini_value().to_string()),
                ("NPatch", self.npatch.ini_value().to_string()),
                ("HdRadar", format_bool(self.hd_radar).to_string()),
                (
                    "SmoothSidebar",
                    format_bool(self.smooth_sidebar).to_string(),
                ),
                (
                    "SmoothOnlineMenus",
                    format_bool(self.smooth_online_menus).to_string(),
                ),
                ("WideMainMenu", format_bool(self.wide_main_menu).to_string()),
                (
                    "SkirmishPanelMap",
                    format_bool(self.skirmish_panel_map).to_string(),
                ),
                ("VSync", format_bool(self.vsync).to_string()),
                (
                    "RenderInterpolation",
                    format_bool(self.render_interpolation).to_string(),
                ),
                (
                    "HighRefreshRateInBattle",
                    format_bool(self.high_refresh_rate_in_battle).to_string(),
                ),
                (
                    "HdMapPreviews",
                    format_bool(self.hd_map_previews).to_string(),
                ),
                ("Language", self.language.clone().unwrap_or_default()),
                (
                    "DetailedEvaText",
                    format_bool(self.detailed_eva_text).to_string(),
                ),
                (
                    "ConvenienceHelp",
                    format_bool(self.convenience_help).to_string(),
                ),
                (
                    "BuildingProductionQueue",
                    format_bool(self.building_production_queue).to_string(),
                ),
                (
                    "CompactSuperTimers",
                    format_bool(self.compact_super_timers).to_string(),
                ),
                (
                    "GroupedSuperTimers",
                    format_bool(self.grouped_super_timers).to_string(),
                ),
                (
                    "SuperweaponBuildingTimers",
                    format_bool(self.superweapon_building_timers).to_string(),
                ),
                (
                    "TerrainDeformation",
                    format_bool(self.terrain_deformation).to_string(),
                ),
                ("SuperweaponLimit", self.superweapon_limit.to_string()),
                (
                    "SkirmishCheats",
                    format_bool(self.skirmish_cheats).to_string(),
                ),
                ("AutoRepair", format_bool(self.auto_repair).to_string()),
                ("RA2Mode", format_bool(self.ra2_mode).to_string()),
                (
                    "RA2MovieProgress",
                    encode_net_id(self.movie_progress[MovieCatalog::RedAlert2 as usize]),
                ),
                (
                    "MinimapBeacons",
                    format_bool(self.minimap_beacons).to_string(),
                ),
                (
                    "ShowStringKeys",
                    format_bool(self.show_string_keys).to_string(),
                ),
                ("ColorVisionMode", self.color_vision.ini_value().to_string()),
                ("HdArt", format_bool(self.hd_art_on).to_string()),
            ],
        }
    }

    pub(crate) fn transform_settings(&self, input: &[u8]) -> Vec<u8> {
        let formatted = self.formatted_sections();
        let output = apply_formatted_section(input, OPTIONS_SECTION, &formatted.options);
        let output = apply_formatted_section(&output, VIDEO_SECTION, &formatted.video);
        let output = apply_formatted_section(&output, AUDIO_SECTION, &formatted.audio);

        let network: Vec<_> = formatted
            .network
            .iter()
            .map(|(key, value)| {
                (
                    *key,
                    value
                        .encode_utf16()
                        .map(|unit| unit as u8)
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let network: Vec<_> = network
            .iter()
            .map(|(key, bytes)| (*key, bytes.as_slice()))
            .collect();
        let output =
            crate::util::ini_writer::set_ini_byte_values(&output, NETWORK_SECTION, &network);
        let output = apply_formatted_section(&output, JIM_SECTION, &formatted.jim);

        crate::util::ini_writer::remove_ini_keys(
            &output,
            JIM_SECTION,
            &[
                "RA2Look",
                "JimIcon",
                "SoundDefaultsApplied",
                "SkipStartupLogo",
                "WindowX",
                "WindowY",
                "WindowWidth",
                "WindowHeight",
                "WindowMaximized",
                "WolTestService",
            ],
        )
    }

    pub(crate) fn commit_settings(&self, ra2_dir: &Path) -> io::Result<()> {
        profile_file::update(ra2_dir, |input| self.transform_settings(input))
    }

    pub(crate) fn commit_jol_preferences(&self, ra2_dir: &Path) -> io::Result<()> {
        profile_file::update(ra2_dir, |input| self.transform_jol_preferences(input))
    }

    pub(crate) fn commit_chat_translation(&self, ra2_dir: &Path) -> io::Result<()> {
        profile_file::update(ra2_dir, |input| self.transform_chat_translation(input))
    }

    pub(crate) fn commit_skipped_update(&self, settings_dir: &Path) -> io::Result<()> {
        profile_file::update(settings_dir, |input| self.transform_skipped_update(input))
    }

    fn transform_skipped_update(&self, input: &[u8]) -> Vec<u8> {
        set_ini_values(
            input,
            JIM_SECTION,
            &[("SkipUpdate", self.skipped_update.as_str())],
        )
    }

    pub(crate) fn commit_online_name(&self, settings_dir: &Path) -> io::Result<()> {
        profile_file::update(settings_dir, |input| self.transform_online_name(input))
    }

    fn transform_online_name(&self, input: &[u8]) -> Vec<u8> {
        set_ini_values(
            input,
            JIM_SECTION,
            &[("OnlineName", self.online_name.as_str())],
        )
    }

    pub(crate) fn commit_online_locale(&self, settings_dir: &Path) -> io::Result<()> {
        profile_file::update(settings_dir, |input| self.transform_online_locale(input))
    }

    fn transform_online_locale(&self, input: &[u8]) -> Vec<u8> {
        let locale = self.online_locale.to_string();
        set_ini_values(input, JIM_SECTION, &[("OnlineLocale", locale.as_str())])
    }

    fn transform_chat_translation(&self, input: &[u8]) -> Vec<u8> {
        let chat = self.chat_translation;
        let language = chat
            .language
            .map_or("off", crate::ui::chat_translation::ChatLanguage::tag);
        let output = set_ini_values(
            input,
            JIM_SECTION,
            &[
                ("TranslateChat", language),
                ("TranslateMatches", format_bool(chat.in_matches)),
            ],
        );

        crate::util::ini_writer::remove_ini_keys(
            &output,
            JIM_SECTION,
            &[
                "TranslateLobby",
                "TranslateRooms",
                "TranslatePrivate",
                "TranslateShowSource",
                "TranslateSameAlphabet",
                "TranslateKnown",
            ],
        )
    }

    fn transform_jol_preferences(&self, input: &[u8]) -> Vec<u8> {
        let p = &self.jol_preferences;
        apply_formatted_section(
            input,
            JOL_OPTIONS_SECTION,
            &[
                ("AllowPage", p.allow_page.to_string()),
                ("AllowFind", p.allow_find.to_string()),
                ("LangFilter", p.lang_filter.to_string()),
                ("LobMusic", p.lobby_music.to_string()),
                ("ShowAll", p.show_all.to_string()),
                ("DisplayAsian", p.display_asian.to_string()),
                ("DisplayLatin", p.display_latin.to_string()),
                ("DisplayBuddies", format_bool(p.display_buddies).to_owned()),
                ("DisplayClan", format_bool(p.display_clan).to_owned()),
            ],
        )
    }

    #[cfg(test)]
    pub(crate) fn commit_settings_with<Read, Write>(
        &self,
        ra2_dir: &Path,
        read: Read,
        write: Write,
    ) -> io::Result<()>
    where
        Read: FnOnce(&Path) -> io::Result<Vec<u8>>,
        Write: FnOnce(&Path, &[u8]) -> io::Result<()>,
    {
        profile_file::update_with(ra2_dir, read, write, |input| self.transform_settings(input))
    }
}

fn read_jol_preferences(
    jol_options: &crate::rules::ini_parser::IniSection,
) -> crate::ui::jol_options::JolPreferences {
    crate::ui::jol_options::JolPreferences {
        allow_page: jol_options.read_int("AllowPage", 1),
        allow_find: jol_options.read_int("AllowFind", 1),
        lang_filter: jol_options.read_int("LangFilter", 1),
        lobby_music: jol_options.read_int("LobMusic", 1),
        show_all: jol_options.read_int("ShowAll", 1),
        display_asian: jol_options.read_int("DisplayAsian", 1),
        display_latin: jol_options.read_int("DisplayLatin", 1),
        display_buddies: jol_options.read_bool("DisplayBuddies", false),
        display_clan: jol_options.read_bool("DisplayClan", false),
    }
}

fn upper_only_volume(value: f64) -> f32 {

    if value >= 1.0 { 1.0 } else { value as f32 }
}

fn format_bool(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn clamp_shift_queue_count(value: i32) -> u32 {
    value.clamp(
        *SHIFT_QUEUE_COUNT_RANGE.start() as i32,
        *SHIFT_QUEUE_COUNT_RANGE.end() as i32,
    ) as u32
}

fn apply_formatted_section<const N: usize>(
    input: &[u8],
    section: &str,
    values: &[(&'static str, String); N],
) -> Vec<u8> {
    let borrowed: Vec<(&str, &str)> = values
        .iter()
        .map(|(key, value)| (*key, value.as_str()))
        .collect();
    set_ini_values(input, section, &borrowed)
}

fn flip_net_id_units(units: &[u16]) -> Vec<u16> {
    units
        .iter()
        .map(|unit| match !unit {
            0 => 0xFFFF,
            flipped => flipped,
        })
        .collect()
}

fn decode_net_id(section: &IniSection, key: &str, catalog: MovieCatalog) -> MovieProgress {
    let units = section.read_comma_hex_utf16(key, &[], NET_ID_UNITS);
    let text = flip_net_id_units(&units);
    let mut tokens = text
        .split(|unit| *unit == u16::from(b' '))
        .filter(|token| !token.is_empty());
    let mut progress = MovieProgress::default();
    if let Some(token) = tokens.next() {
        progress.soviet = crate::util::native_string::crt_wcstol(token, 10).wrapping_sub(1);
        if let Some(token) = tokens.next() {
            progress.allied = crate::util::native_string::crt_wcstol(token, 10).wrapping_sub(1);
        }
    }
    let last = catalog.full_progress();
    let clamp = |value, last| {
        if (-1..=last).contains(&value) {
            value
        } else {
            -1
        }
    };
    progress.soviet = clamp(progress.soviet, last.soviet);
    progress.allied = clamp(progress.allied, last.allied);
    progress
}

fn encode_net_id(progress: MovieProgress) -> String {
    let text = format!(
        "{} {}",
        progress.soviet.wrapping_add(1),
        progress.allied.wrapping_add(1)
    );
    let units: Vec<u16> = text.encode_utf16().collect();
    crate::rules::ini_value::encode_comma_hex_utf16(&flip_net_id_units(&units))
}

#[cfg(all(test, tests_app))]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[test]
    fn network_settings_read_native_defaults_and_narrow_socket_only() {
        let defaults = load_snapshot(&RetailStartupOptions::default(), b"").retained_profile;
        assert_eq!((defaults.network_socket, defaults.network_card), (65535, 0));
        assert!(defaults.network_destination.is_empty());
        let loaded = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Network]\nSocket=65536\nNetCard=-2\nDestNet=  aa.bb.cc.dd  \n",
        )
        .retained_profile;
        assert_eq!((loaded.network_socket, loaded.network_card), (0, -2));
        assert_eq!(loaded.network_destination, "aa.bb.cc.dd");
    }

    #[test]
    fn destination_round_trips_native_bytes_without_utf8_encoding() {
        let loaded = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Network]\nDestNet=1\xe9.2.3.4\n",
        )
        .retained_profile;
        let output = loaded.transform_settings(b"[Network]\nDestNet=old\n");
        let reloaded = load_snapshot(&RetailStartupOptions::default(), &output).retained_profile;
        assert_eq!(loaded.network_destination, "1é.2.3.4");
        assert_eq!(reloaded.network_destination, loaded.network_destination);
    }

    #[test]
    fn network_section_crc_is_the_crc_engine_of_its_name() {
        assert_eq!(
            crate::assets::mix_hash::crc_engine(NETWORK_SECTION.as_bytes()),
            0x70CA_A741
        );
    }

    fn load_snapshot(startup: &RetailStartupOptions, bytes: &[u8]) -> RetailOptionsLoad {
        RetailOptionsLoad::from_settings_with(Path::new("C:/retail"), startup, |_| {
            Ok(bytes.to_vec())
        })
    }

    #[test]
    fn profile_defaults_match_optionsclass() {
        let profile = RetailOptionsProfile::default();
        assert_eq!(profile.game_speed, 3);
        assert_eq!(profile.difficulty, 1);
        assert_eq!(profile.camp_difficulty, 0);
        assert_eq!(profile.scroll_method, 0);
        assert_eq!(profile.scroll_rate, 3);
        assert!(profile.auto_scroll);
        assert_eq!(profile.detail_level, 2);
        assert!(profile.sidebar_cameo_text);
        assert!(profile.unit_action_lines);
        assert!(!profile.show_hidden);
        assert!(profile.tooltips);
        assert_eq!(profile.screen_width, -1);
        assert_eq!(profile.screen_height, -1);
        assert!(!profile.stretch_movies);
        assert!(!profile.allow_hi_res_modes);
        assert!(!profile.allow_mode_toggle);
        assert!(!profile.allow_vram_sidebar);
        assert_eq!(profile.sound_volume.to_bits(), 0.7_f32.to_bits());
        assert_eq!(profile.voice_volume.to_bits(), 0.7_f32.to_bits());
        assert_eq!(profile.score_volume.to_bits(), 0.4_f32.to_bits());
        assert!(!profile.is_score_repeat);
        assert!(!profile.is_score_shuffle);
        assert_eq!(profile.sound_latency, 9);
        assert!(profile.in_game_music);
    }

    #[test]
    fn jol_preferences_read_with_constant_defaults_and_write_in_native_order() {
        use crate::ui::jol_options::JolPreferences;
        let mut profile = RetailOptionsProfile::default();
        profile.apply_ini(&IniFile::from_str("[WOnline]\nNick=x\n"));
        assert_eq!(profile.jol_preferences, JolPreferences::default());
        profile.apply_ini(&IniFile::from_str(
            "[WOnline]\nLobMusic=$2\nAllowPage=0\nDisplayClan=yes\n",
        ));
        assert_eq!(
            profile.jol_preferences,
            JolPreferences {
                allow_page: 0,
                lobby_music: 2,
                display_clan: true,
                ..JolPreferences::default()
            },
            "ReadInt takes $ hex; ReadBool takes yes"
        );

        profile.apply_ini(&IniFile::from_str("[WOnline]\n"));
        assert_eq!(profile.jol_preferences, JolPreferences::default());

        profile.jol_preferences = JolPreferences {
            allow_page: 0,
            display_buddies: true,
            ..JolPreferences::default()
        };
        let written = profile.transform_jol_preferences(
            b"[WOnline]\r\nNick=x\r\nLobMusic=$2\r\n[MultiPlayer]\r\nObserverMode=1\r\n",
        );
        let ini = IniFile::from_bytes(&written).unwrap();
        let jol_options = ini.section("WOnline").unwrap();
        assert_eq!(jol_options.get_for_test("Nick"), Some("x"));
        assert_eq!(jol_options.get_for_test("AllowPage"), Some("0"));
        assert_eq!(jol_options.get_for_test("LobMusic"), Some("1"));
        assert_eq!(jol_options.get_for_test("DisplayBuddies"), Some("yes"));
        assert_eq!(jol_options.get_for_test("DisplayClan"), Some("no"));
        assert_eq!(
            ini.section("MultiPlayer")
                .unwrap()
                .get_for_test("ObserverMode"),
            Some("1")
        );

        let fresh = profile.transform_jol_preferences(b"[WOnline]\r\nNick=x\r\n");
        let text = String::from_utf8_lossy(&fresh);
        let order: Vec<_> = [
            "Nick",
            "AllowPage",
            "AllowFind",
            "LangFilter",
            "LobMusic",
            "ShowAll",
            "DisplayAsian",
            "DisplayLatin",
            "DisplayBuddies",
            "DisplayClan",
        ]
        .iter()
        .map(|key| text.find(&format!("{key}=")).unwrap())
        .collect();
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    }

    #[test]
    fn profile_load_uses_native_typed_semantics_and_clamps() {
        let ini = IniFile::from_str(
            "[Options]\n\
             GameSpeed=not-a-number\n\
             Difficulty=99\n\
             CampDifficulty=-7\n\
             ScrollMethod=$2A\n\
             ScrollRate=-19\n\
             AutoScroll=maybe\n\
             DetailLevel=9\n\
             SidebarCameoText=Nope\n\
             UnitActionLines=Yikes\n\
             ShowHidden=1anything\n\
             ToolTips=0anything\n\
             [Video]\n\
             ScreenWidth=640\n\
             ScreenHeight=480\n\
             StretchMovies=TRUE\n\
             AllowHiResModes=YES\n\
             AllowModeToggle=1\n\
             AllowVRAMSidebar=No\n\
             [Audio]\n\
             SoundVolume=-0.250000\n\
             VoiceVolume=75% trailing\n\
             ScoreVolume=4.0\n\
             IsScoreRepeat=TRUE\n\
             IsScoreShuffle=No\n\
             SoundLatency=65537\n\
             InGameMusic=FALSE\n",
        );
        let mut profile = RetailOptionsProfile::default();
        profile.apply_ini(&ini);

        assert_eq!(profile.game_speed, 0, "present malformed decimal uses atoi");
        assert_eq!(profile.difficulty, 4);
        assert_eq!(profile.camp_difficulty, 0);
        assert_eq!(profile.scroll_method, 0x2a);
        assert_eq!(profile.scroll_rate, -19, "unbounded Options integer");
        assert!(
            profile.auto_scroll,
            "invalid bool preserves current default"
        );
        assert_eq!(profile.detail_level, 2);
        assert!(!profile.sidebar_cameo_text);
        assert!(profile.unit_action_lines);
        assert!(profile.show_hidden);
        assert!(!profile.tooltips);
        assert_eq!((profile.screen_width, profile.screen_height), (640, 480));
        assert!(profile.stretch_movies);
        assert!(profile.allow_hi_res_modes);
        assert!(profile.allow_mode_toggle);
        assert!(!profile.allow_vram_sidebar);
        assert_eq!(
            profile.sound_volume, -0.25,
            "negative profile gain survives"
        );
        let expected_percent = (f64::from(75.0_f32) * 0.01) as f32;
        assert_eq!(profile.voice_volume.to_bits(), expected_percent.to_bits());
        assert_eq!(profile.score_volume, 1.0, "upper clamp only");
        assert!(profile.is_score_repeat);
        assert!(!profile.is_score_shuffle);
        assert_eq!(profile.sound_latency, 1, "native low-16-bit narrowing");
        assert!(!profile.in_game_music);
    }

    #[test]
    fn missing_keys_preserve_current_fields() {
        let mut profile = RetailOptionsProfile {
            scroll_rate: 123,
            voice_volume: -0.375,
            allow_vram_sidebar: true,
            ..RetailOptionsProfile::default()
        };
        profile.apply_ini(&IniFile::from_str(
            "[Options]\nGameSpeed=5\n[Audio]\nSoundVolume=0.25\n",
        ));
        assert_eq!(profile.scroll_rate, 123);
        assert_eq!(profile.voice_volume, -0.375);
        assert!(profile.allow_vram_sidebar);
    }

    #[test]
    fn first_start_preserves_imported_audio_and_keeps_saved_choices() {
        let audio = |p: &RetailOptionsProfile| {
            (
                p.sound_volume,
                p.voice_volume,
                p.score_volume,
                p.is_score_repeat,
                p.is_score_shuffle,
                p.sound_latency,
                p.in_game_music,
            )
        };
        let startup = RetailStartupOptions::default();

        let old = b"[Options]\nGameSpeed=5\n[Audio]\nSoundVolume=0.5\nVoiceVolume=0.6\n\
ScoreVolume=0.3\nIsScoreShuffle=yes\nSoundLatency=4\nInGameMusic=no\n[JIM]\nZoom=150\n";
        let first = load_snapshot(&startup, old).retained_profile;
        assert_eq!(first.sound_volume, 0.5);
        assert_eq!(first.voice_volume, 0.6);
        assert_eq!(first.score_volume, 0.3);
        assert!(first.is_score_shuffle);
        assert!(!first.in_game_music);
        assert_eq!(first.game_speed, 5);

        let chosen = RetailOptionsProfile {
            sound_volume: 0.25,
            ..first
        };
        let saved = chosen.transform_settings(old);
        let second = load_snapshot(&startup, &saved).retained_profile;
        assert_eq!(audio(&second), audio(&chosen));
    }

    #[test]
    fn width_only_snapshot_uses_fallback_window_then_rereads_retained_width() {
        let reads = Cell::new(0);
        let load = RetailOptionsLoad::from_settings_with(
            Path::new("C:/retail"),
            &RetailStartupOptions::default(),
            |path| {
                reads.set(reads.get() + 1);
                assert_eq!(path, Path::new("C:/retail").join(profile_file::FILENAME));
                Ok(b"[Options]\nGameSpeed=5\n[Video]\nScreenWidth=640\n".to_vec())
            },
        );

        assert_eq!(reads.get(), 1, "both semantic reads share one snapshot");
        assert_eq!(
            load.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                load.retained_profile.screen_width,
                load.retained_profile.screen_height,
            ),
            (640, 600)
        );
        assert_eq!(
            load.retained_profile.game_speed, 5,
            "the later pass still loads non-Video profile fields"
        );
    }

    #[test]
    fn ordinary_frontend_size_is_independent_of_game_profile_and_launcher_edits() {
        for (width, height) in [(640, 480), (800, 600), (1024, 768)] {
            let ini = format!("[Video]\nScreenWidth={width}\nScreenHeight={height}\n");
            let load = load_snapshot(&RetailStartupOptions::default(), ini.as_bytes());
            assert_eq!(load.startup_shell_screen, RETAIL_SHELL_SIZE);
            assert_eq!(
                (
                    load.retained_profile.screen_width,
                    load.retained_profile.screen_height
                ),
                (width, height)
            );
        }
    }

    #[test]
    fn explicit_mode_toggle_selects_low_startup_without_replacing_game_preference() {
        let load = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Video]\nAllowModeToggle=yes\nScreenWidth=1024\nScreenHeight=768\n",
        );
        assert_eq!(
            load.startup_shell_screen,
            ScreenSize {
                width: 640,
                height: 480
            }
        );
        assert_eq!(
            (
                load.retained_profile.screen_width,
                load.retained_profile.screen_height
            ),
            (1024, 768)
        );
    }

    #[test]
    fn player_window_opens_at_1024x768_in_place_of_the_800x600_shell() {
        let defaults = RetailStartupOptions::default();
        let no_file = RetailOptionsLoad::without_settings(&defaults);
        let game_size = load_snapshot(&defaults, b"[Video]\nScreenWidth=640\nScreenHeight=480\n");
        for load in [no_file, game_size] {
            assert_eq!(
                player_launch_window_size(load.startup_shell_screen),
                ScreenSize {
                    width: 1024,
                    height: 768
                }
            );
        }
        let toggle = load_snapshot(&defaults, b"[Video]\nAllowModeToggle=yes\n");
        assert_eq!(
            player_launch_window_size(toggle.startup_shell_screen),
            ScreenSize {
                width: 640,
                height: 480
            }
        );
    }

    #[test]
    fn present_ini_key_overrides_argv_while_missing_key_keeps_argv_default() {
        let startup = RetailStartupOptions {
            screen_width: 1024,
            screen_height: 768,
            ..RetailStartupOptions::default()
        };
        let load = load_snapshot(&startup, b"[Video]\nScreenWidth=640\n");

        assert_eq!(
            load.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                load.retained_profile.screen_width,
                load.retained_profile.screen_height,
            ),
            (640, 768)
        );

        let missing_both = load_snapshot(&startup, b"[Options]\nGameSpeed=4\n");
        assert_eq!(
            missing_both.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                missing_both.retained_profile.screen_width,
                missing_both.retained_profile.screen_height,
            ),
            (1024, 768)
        );
    }

    #[test]
    fn no_snapshot_paths_preserve_complete_argv_and_fallback_partial_argv() {
        let complete = RetailStartupOptions {
            screen_width: 1024,
            screen_height: 768,
            ..RetailStartupOptions::default()
        };
        let missing =
            RetailOptionsLoad::from_settings_with(Path::new("C:/retail"), &complete, |_| {
                Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
            });
        assert_eq!(
            missing.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                missing.retained_profile.screen_width,
                missing.retained_profile.screen_height,
            ),
            (1024, 768)
        );

        let partial = RetailStartupOptions {
            screen_width: 1280,
            screen_height: SCREEN_SIZE_UNSET,
            ..RetailStartupOptions::default()
        };
        let partial = RetailOptionsLoad::without_settings(&partial);
        assert_eq!(
            partial.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                partial.retained_profile.screen_width,
                partial.retained_profile.screen_height,
            ),
            (800, 600)
        );
    }

    #[test]
    fn malformed_screen_integer_keeps_native_typed_reader_behavior() {
        let load = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Video]\nScreenWidth=not-a-number\nScreenHeight=480\n",
        );

        assert_eq!(
            load.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                load.retained_profile.screen_width,
                load.retained_profile.screen_height,
            ),
            (0, 480)
        );
    }

    #[test]
    fn jim_display_preferences_round_trip_in_their_own_section() {
        use crate::ui::main_menu_dialogs::options::{SidebarColumns, SidebarSize, Zoom};
        let defaults = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Video]\nScreenWidth=800\n",
        );
        assert!(!defaults.retained_profile.full_screen);
        assert_eq!(defaults.retained_profile.zoom, Zoom::Auto);
        assert!(!defaults.retained_profile.original_shape);
        assert_eq!(defaults.retained_profile.sidebar, SidebarSize::Normal);

        assert_eq!(
            defaults.retained_profile.sidebar_columns,
            SidebarColumns::Three
        );
        assert!(!defaults.retained_profile.yr_original_style);

        assert!(!defaults.retained_profile.shift_queue);

        assert!(!defaults.retained_profile.solo_skirmish);
        assert_eq!(
            defaults.retained_profile.shift_queue_count,
            DEFAULT_SHIFT_QUEUE_COUNT
        );

        let load = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nFullScreen=yes\nZoom=2\nOriginalShape=yes\nSidebar=150\nShiftQueue=yes\nShiftQueueCount=8\nSoloSkirmish=yes\n",
        );
        assert!(load.retained_profile.full_screen);

        assert_eq!(load.retained_profile.zoom, Zoom::Percent(200));
        assert!(load.retained_profile.original_shape);
        assert_eq!(load.retained_profile.sidebar, SidebarSize::Large);
        assert!(!load.retained_profile.yr_original_style);
        assert!(!load.retained_profile.skip_intro);
        assert!(load.retained_profile.shift_queue);
        assert!(load.retained_profile.solo_skirmish);
        assert_eq!(load.retained_profile.shift_queue_count, 8);

        let unknown = load_snapshot(&RetailStartupOptions::default(), b"[JIM]\nZoom=9\n");
        assert_eq!(unknown.retained_profile.zoom, Zoom::Auto);

        let unknown_columns = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nSidebarColumns=9\n",
        );
        assert_eq!(
            unknown_columns.retained_profile.sidebar_columns,
            SidebarColumns::Two
        );

        let profile = RetailOptionsProfile {
            full_screen: true,
            zoom: Zoom::Percent(150),
            original_shape: true,
            sidebar: SidebarSize::ExtraLarge,
            sidebar_columns: SidebarColumns::Four,
            yr_original_style: true,
            skip_intro: true,
            show_string_keys: true,
            shift_queue: true,
            shift_queue_count: 7,
            solo_skirmish: true,
            ..RetailOptionsProfile::default()
        };
        let output =
            String::from_utf8(profile.transform_settings(b"[Video]\r\nScreenWidth=800\r\n"))
                .unwrap();
        assert!(
            output.contains(
                "[JIM]\r\nFullScreen=yes\r\nZoom=150\r\nOriginalShape=yes\r\nSidebar=200\r\nSidebarColumns=4\r\nYROriginalStyle=yes\r\nSkipIntro=yes\r\nShiftQueue=yes\r\nShiftQueueCount=7\r\nSoloSkirmish=yes\r\n"
            ),
            "{output}"
        );
        let reread = load_snapshot(&RetailStartupOptions::default(), output.as_bytes());
        assert!(reread.retained_profile.full_screen);
        assert_eq!(reread.retained_profile.zoom, Zoom::Percent(150));
        assert!(reread.retained_profile.original_shape);
        assert_eq!(reread.retained_profile.sidebar, SidebarSize::ExtraLarge);
        assert_eq!(
            reread.retained_profile.sidebar_columns,
            SidebarColumns::Four
        );
        assert!(reread.retained_profile.yr_original_style);
        assert!(reread.retained_profile.skip_intro);
        assert!(reread.retained_profile.show_string_keys);
        assert!(reread.retained_profile.shift_queue);
        assert!(reread.retained_profile.solo_skirmish);
        assert_eq!(reread.retained_profile.shift_queue_count, 7);

        let legacy = b"[JIM]\nSkipStartupLogo=yes\n";
        let load = load_snapshot(&RetailStartupOptions::default(), legacy);
        assert!(load.retained_profile.skip_intro);
        let written = String::from_utf8(load.retained_profile.transform_settings(legacy)).unwrap();
        assert!(
            written.contains("SkipIntro=yes") && !written.contains("SkipStartupLogo"),
            "{written}"
        );
    }

    #[test]
    fn chat_translation_writes_its_settings_and_drops_the_retired_keys() {
        use crate::ui::chat_translation::{ChatLanguage, ChatTranslation};
        let startup = RetailStartupOptions::default();
        let old = b"[JIM]\r\nZoom=150\r\nTranslateMatches=no\r\nTranslateKnown=en,ko\r\n";

        let mut profile = load_snapshot(&startup, old).retained_profile;
        assert!(!profile.chat_translation.in_matches);
        profile.chat_translation.language = Some(ChatLanguage::Korean);
        let output = profile.transform_chat_translation(old);
        let text = String::from_utf8(output.clone()).unwrap();
        assert!(
            text.contains("Zoom=150")
                && text.contains("TranslateChat=ko")
                && text.contains("TranslateMatches=no")
                && !text.contains("TranslateKnown"),
            "{text}"
        );
        let reread = load_snapshot(&startup, &output).retained_profile;
        assert_eq!(reread.chat_translation, profile.chat_translation);

        let off = RetailOptionsProfile::default().transform_chat_translation(&output);
        let reread = load_snapshot(&startup, &off).retained_profile;
        assert_eq!(reread.chat_translation, ChatTranslation::default());
    }

    #[test]
    fn options_accept_leaves_the_chat_translation_key_alone() {
        let startup = RetailStartupOptions::default();
        let accepted =
            RetailOptionsProfile::default().transform_settings(b"[JIM]\r\nTranslateChat=ko\r\n");
        assert_eq!(
            load_snapshot(&startup, &accepted)
                .retained_profile
                .chat_translation
                .language,
            Some(crate::ui::chat_translation::ChatLanguage::Korean)
        );
        assert_eq!(
            load_snapshot(&startup, b"[JIM]\r\nTranslateChat=ja\r\n")
                .retained_profile
                .chat_translation
                .language,
            None
        );
    }

    #[test]
    fn obsolete_window_and_icon_settings_retire() {
        let startup = RetailStartupOptions::default();
        let output = RetailOptionsProfile::default().transform_settings(
            b"[JIM]\nWindowX=5\nWindowY=6\nWindowWidth=1280\nWindowHeight=720\n\
              WindowMaximized=yes\nJimIcon=no\n",
        );
        let ini = IniFile::from_bytes(&output).unwrap();
        let jim = ini.section(JIM_SECTION).unwrap();
        assert!(!jim.keys().any(|key| key.starts_with("Window") || key == "JimIcon"));
        let unset = load_snapshot(&startup, &output).retained_profile;

        assert!(!unset.lock_cursor);
        assert!(!unset.hd_radar && !unset.smooth_sidebar && unset.hd_map_previews);
        assert!(!unset.smooth_online_menus && !unset.wide_main_menu);
        assert!(!unset.skirmish_panel_map);
        assert_eq!(unset.graphics_api, GraphicsApi::Auto);
        let changed = RetailOptionsProfile {
            lock_cursor: true,
            graphics_api: GraphicsApi::DirectX12,
            hd_radar: true,
            smooth_sidebar: true,
            smooth_online_menus: true,
            wide_main_menu: true,
            skirmish_panel_map: true,
            hd_map_previews: false,
            ..RetailOptionsProfile::default()
        }
        .transform_settings(b"");
        let changed = load_snapshot(&startup, &changed).retained_profile;
        assert!(changed.lock_cursor);
        assert!(changed.hd_radar && changed.smooth_sidebar && !changed.hd_map_previews);
        assert!(changed.smooth_online_menus && changed.wide_main_menu);
        assert!(changed.skirmish_panel_map);
        assert_eq!(changed.graphics_api, GraphicsApi::DirectX12);

        let typed = load_snapshot(&startup, b"[JIM]\nGraphicsAPI=DirectX12\n").retained_profile;
        assert_eq!(typed.graphics_api, GraphicsApi::DirectX12);
        assert_eq!(typed.graphics_api.backend(), Some(wgpu::Backend::Dx12));
        let typed = load_snapshot(&startup, b"[JIM]\nGraphicsAPI= Vulkan \n").retained_profile;
        assert_eq!(typed.graphics_api.backend(), Some(wgpu::Backend::Vulkan));
        let typed = load_snapshot(&startup, b"[JIM]\nGraphicsAPI=unknown\n").retained_profile;
        assert_eq!(typed.graphics_api, GraphicsApi::Auto);
    }

    #[test]
    fn opengl_in_jim_ini_selects_gl_and_survives_a_settings_save() {
        let startup = RetailStartupOptions::default();
        let input = b"[JIM]\nGraphicsAPI=OpenGL\n";
        let profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.graphics_api.backend(), Some(wgpu::Backend::Gl));
        let saved = profile.transform_settings(b"");
        let reloaded = load_snapshot(&startup, &saved).retained_profile;
        assert_eq!(reloaded.graphics_api.backend(), Some(wgpu::Backend::Gl));
    }

    #[test]
    fn vsync_starts_on_and_an_unticked_box_round_trips() {
        let startup = RetailStartupOptions::default();
        let unset = load_snapshot(&startup, b"[JIM]\n").retained_profile;
        assert!(unset.vsync);
        let off = RetailOptionsProfile {
            vsync: false,
            ..RetailOptionsProfile::default()
        }
        .transform_settings(b"");
        let ini = IniFile::from_bytes(&off).unwrap();
        assert!(!ini.section(JIM_SECTION).unwrap().read_bool("VSync", true));
        assert!(!load_snapshot(&startup, &off).retained_profile.vsync);
    }

    #[test]
    fn high_refresh_rate_in_battle_round_trips_independently_of_vsync() {
        let startup = RetailStartupOptions::default();
        let saved = b"[JIM]\nVSync=no\n";
        let mut profile = load_snapshot(&startup, saved).retained_profile;
        assert!(!profile.high_refresh_rate_in_battle);

        profile.high_refresh_rate_in_battle = true;
        let enabled = profile.transform_settings(saved);
        let mut profile = load_snapshot(&startup, &enabled).retained_profile;
        assert!(profile.high_refresh_rate_in_battle);
        assert!(!profile.vsync);

        profile.high_refresh_rate_in_battle = false;
        let disabled = profile.transform_settings(&enabled);
        let jim = IniFile::from_bytes(&disabled).unwrap();
        assert!(
            !jim
                .section(JIM_SECTION)
                .unwrap()
                .read_bool("HighRefreshRateInBattle", true)
        );
    }

    #[test]
    fn display_preference_round_trips_through_the_jim_section() {
        use crate::ui::main_menu_dialogs::options::DisplayTarget;
        let startup = RetailStartupOptions::default();

        for input in [
            b"".as_slice(),
            b"[JIM]\n".as_slice(),
            b"[JIM]\nDisplay=\n".as_slice(),
        ] {
            assert_eq!(
                load_snapshot(&startup, input).retained_profile.display,
                DisplayTarget::Auto
            );
        }

        let named = load_snapshot(&startup, b"[JIM]\nDisplay=\\\\.\\DISPLAY2\n");
        assert_eq!(
            named.retained_profile.display,
            DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned())
        );

        let profile = RetailOptionsProfile {
            display: DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned()),
            ..RetailOptionsProfile::default()
        };
        let output = profile.transform_settings(b"[Video]\r\nScreenWidth=800\r\n");
        assert!(
            String::from_utf8_lossy(&output).contains("Display=\\\\.\\DISPLAY1\r\n"),
            "{}",
            String::from_utf8_lossy(&output)
        );
        assert_eq!(
            load_snapshot(&startup, &output).retained_profile.display,
            DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned())
        );

        let auto = RetailOptionsProfile::default()
            .transform_settings(b"[JIM]\nDisplay=\\\\.\\DISPLAY1\n");
        assert_eq!(
            load_snapshot(&startup, &auto).retained_profile.display,
            DisplayTarget::Auto
        );

        let id = "wasapi:{0.0.0.00000000}.{714675b0-811f-40ca-88b2-19e4cfed530b}";
        let picked = RetailOptionsProfile {
            audio_output: id.to_owned(),
            ..RetailOptionsProfile::default()
        }
        .transform_settings(b"[Video]\r\nScreenWidth=800\r\n");
        assert_eq!(
            load_snapshot(&startup, &picked)
                .retained_profile
                .audio_output,
            id
        );
        assert_eq!(
            load_snapshot(&startup, &auto).retained_profile.audio_output,
            ""
        );
    }

    #[test]
    fn skipped_update_round_trips_and_survives_the_quit_writer() {
        let startup = RetailStartupOptions::default();
        let input = b"[JIM]\nTranslateChat=off\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.skipped_update, "");
        profile.skipped_update = "0.2.4".to_owned();
        let written = profile.transform_skipped_update(input);
        assert!(String::from_utf8_lossy(&written).contains("TranslateChat=off"));

        let quit = load_snapshot(&startup, input)
            .retained_profile
            .transform_settings(&written);
        assert_eq!(
            load_snapshot(&startup, &quit)
                .retained_profile
                .skipped_update,
            "0.2.4"
        );
    }

    #[test]
    fn online_name_round_trips_and_survives_the_quit_writer() {
        let startup = RetailStartupOptions::default();
        let input = b"[JIM]\nTranslateChat=off\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.online_name, "");
        profile.online_name = "Boris_2".to_owned();
        let written = profile.transform_online_name(input);
        assert!(String::from_utf8_lossy(&written).contains("TranslateChat=off"));

        let quit = load_snapshot(&startup, input)
            .retained_profile
            .transform_settings(&written);
        assert_eq!(
            load_snapshot(&startup, &quit).retained_profile.online_name,
            "Boris_2"
        );
    }

    #[test]
    fn online_locale_round_trips_survives_the_quit_writer_and_drops_unknown_ones() {
        let startup = RetailStartupOptions::default();
        let input = b"[JIM]\nOnlineName=Boris_2\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.online_locale, 0);
        profile.online_locale = 15;
        let written = profile.transform_online_locale(input);
        assert!(String::from_utf8_lossy(&written).contains("OnlineName=Boris_2"));
        let quit = load_snapshot(&startup, input)
            .retained_profile
            .transform_settings(&written);
        assert_eq!(
            load_snapshot(&startup, &quit)
                .retained_profile
                .online_locale,
            15
        );

        for (value, kept) in [("37", 37), ("38", 0), ("-1", 0)] {
            let input = format!("[JIM]\nOnlineLocale={value}\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.online_locale, kept, "{value}");
        }
    }

    #[test]
    fn touch_controls_default_on_and_round_trip() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(&startup, b"[JIM]\n").retained_profile;
        assert!(profile.touch_controls);
        profile.touch_controls = false;
        let written = profile.transform_settings(b"[JIM]\n");
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .touch_controls
        );
    }

    #[test]
    fn mouse_wheel_zoom_preference_round_trips_in_the_existing_jim_section() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .mouse_wheel_zoom
        );
        let input = b"[JIM]\nMouseWheelZoom=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.mouse_wheel_zoom);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .mouse_wheel_zoom
        );
        profile.mouse_wheel_zoom = false;
        let written = profile.transform_settings(&written);
        let reloaded = load_snapshot(&startup, &written).retained_profile;
        assert!(!reloaded.mouse_wheel_zoom);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn right_click_orders_preference_defaults_off_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .right_click_orders
        );
        let input = b"[JIM]\nRightClickOrders=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.right_click_orders);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .right_click_orders
        );
        profile.right_click_orders = false;
        let written = profile.transform_settings(&written);
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .right_click_orders
        );
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn minimap_beacons_preference_defaults_off_and_round_trips() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(&startup, b"").retained_profile;
        assert!(!profile.minimap_beacons);
        profile.minimap_beacons = true;
        let written = profile.transform_settings(b"[JIM]\nUnowned=keep\n");
        assert!(String::from_utf8_lossy(&written).contains("MinimapBeacons=yes"));
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .minimap_beacons
        );
    }

    #[test]
    fn commander_feedback_switch_defaults_on_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(
            load_snapshot(&startup, b"")
                .retained_profile
                .commander_feedback,
            "a stock profile shows the clips"
        );
        for (value, expected) in [("no", false), ("yes", true)] {
            let input = format!("[JIM]\nCommanderFeedback={value}\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.commander_feedback, expected);
            let written = profile.transform_settings(input.as_bytes());
            assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
            assert_eq!(
                load_snapshot(&startup, &written)
                    .retained_profile
                    .commander_feedback,
                expected
            );
        }
    }

    #[test]
    fn health_bar_modes_read_and_round_trip() {
        use crate::ui::main_menu_dialogs::options::HealthBarMode;

        let startup = RetailStartupOptions::default();
        assert_eq!(
            load_snapshot(&startup, b"").retained_profile.health_bars,
            HealthBarMode::Vanilla
        );
        for (value, expected) in [
            (0, HealthBarMode::Vanilla),
            (1, HealthBarMode::Always),
            (2, HealthBarMode::AlwaysExceptFull),
            (7, HealthBarMode::Vanilla),
        ] {
            let input = format!("[JIM]\nHealthBars={value}\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.health_bars, expected, "HealthBars={value}");
            let written = String::from_utf8(profile.transform_settings(input.as_bytes())).unwrap();
            assert!(written.contains("Unowned=keep"), "{written}");
            assert_eq!(
                load_snapshot(&startup, written.as_bytes())
                    .retained_profile
                    .health_bars,
                expected,
                "HealthBars={value} survives the profile writer"
            );
        }
    }

    #[test]
    fn color_vision_modes_read_and_round_trip() {
        use crate::ui::main_menu_dialogs::options::ColorVisionMode;

        let startup = RetailStartupOptions::default();
        assert_eq!(
            load_snapshot(&startup, b"").retained_profile.color_vision,
            ColorVisionMode::Off
        );
        for (value, expected) in [
            (0, ColorVisionMode::Off),
            (1, ColorVisionMode::Generic),
            (2, ColorVisionMode::Deuteranopia),
            (3, ColorVisionMode::Protanopia),
            (4, ColorVisionMode::Tritanopia),
            (7, ColorVisionMode::Off),
            (-1, ColorVisionMode::Off),
        ] {
            let input = format!("[JIM]\nColorVisionMode={value}\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.color_vision, expected, "ColorVisionMode={value}");
            let written = String::from_utf8(profile.transform_settings(input.as_bytes())).unwrap();
            assert!(written.contains("Unowned=keep"), "{written}");
            assert_eq!(
                load_snapshot(&startup, written.as_bytes())
                    .retained_profile
                    .color_vision,
                expected,
                "ColorVisionMode={value} survives the profile writer"
            );
        }
    }

    #[test]
    fn profile_writer_persists_the_npatch_setting() {
        use crate::util::npatch_launch::NpatchSetting;

        let startup = RetailStartupOptions::default();
        let profile = RetailOptionsProfile {
            npatch: NpatchSetting::Off,
            ..RetailOptionsProfile::default()
        };
        let saved = profile.transform_settings(b"");
        assert_eq!(
            load_snapshot(&startup, &saved).retained_profile.npatch,
            NpatchSetting::Off
        );
    }

    #[test]
    fn hd_art_reads_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(!load_snapshot(&startup, b"").retained_profile.hd_art_on);
        let input = b"[JIM]\nHdArt=yes\nUnowned=keep\n";
        let profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.hd_art_on);
        let written = String::from_utf8(profile.transform_settings(input)).unwrap();
        assert!(written.contains("Unowned=keep"), "{written}");
        assert!(written.contains("HdArt=yes"), "{written}");
        assert!(
            load_snapshot(&startup, written.as_bytes())
                .retained_profile
                .hd_art_on
        );
        let off = b"[JIM]\nHdArt=no\n";
        assert!(!load_snapshot(&startup, off).retained_profile.hd_art_on);
    }

    #[test]
    fn the_custom_end_game_switches_round_trip_independently() {
        let startup = RetailStartupOptions::default();
        let stock = load_snapshot(&startup, b"").retained_profile;
        assert!(!stock.custom_end_game_banner, "verdict defaults off");
        assert!(!stock.custom_end_game_score, "score page defaults off");
        assert!(!stock.custom_end_game_movie, "movie defaults off");
        for key in [
            "CustomEndGameBanner",
            "CustomEndGameScore",
            "CustomEndGameMovie",
        ] {
            let input = format!("[JIM]\n{key}=yes\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            let (banner, score, movie) = (
                profile.custom_end_game_banner,
                profile.custom_end_game_score,
                profile.custom_end_game_movie,
            );
            let on = match key {
                "CustomEndGameBanner" => banner,
                "CustomEndGameScore" => score,
                _ => movie,
            };
            assert!(on, "{key}=yes switched its own key on");
            assert_eq!(
                (banner, score, movie),
                (
                    key == "CustomEndGameBanner",
                    key == "CustomEndGameScore",
                    key == "CustomEndGameMovie"
                ),
                "{key}=yes left the other two alone"
            );
            let written = profile.transform_settings(input.as_bytes());
            let text = String::from_utf8_lossy(&written).into_owned();
            assert!(text.contains("Unowned=keep"));
            assert!(
                text.contains(&format!("{key}=yes")),
                "{key} is written back"
            );
            let reloaded = load_snapshot(&startup, &written).retained_profile;
            assert_eq!(
                (
                    reloaded.custom_end_game_banner,
                    reloaded.custom_end_game_score,
                    reloaded.custom_end_game_movie
                ),
                (banner, score, movie),
                "{key} survives a write and reread"
            );
        }
    }

    #[test]
    fn original_yr_style_and_saved_tank_smoothing_round_trip_independently() {
        let startup = RetailStartupOptions::default();
        assert!(
            load_snapshot(&startup, b"")
                .retained_profile
                .render_interpolation
        );
        for style in [false, true] {
            let input = format!(
                "[JIM]\nYROriginalStyle={}\nRenderInterpolation={}\nRA2Look=yes\nWolTestService=yes\nUnowned=keep\n",
                format_bool(style),
                format_bool(!style),
            );
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.yr_original_style, style);
            let written = profile.transform_settings(input.as_bytes());
            let text = String::from_utf8_lossy(&written);
            assert!(!text.contains("RA2Look="));
            assert_eq!(profile.render_interpolation, !style);
            assert!(!text.contains("WolTestService="), "{text}");
            assert!(text.contains("Unowned=keep"));
            let reloaded = load_snapshot(&startup, &written).retained_profile;
            assert_eq!(reloaded.yr_original_style, style);
            assert_eq!(reloaded.render_interpolation, !style);
        }
    }

    #[test]
    fn yr_original_style_defaults_to_ra2_and_reads_only_its_own_key() {
        let defaults = load_snapshot(&RetailStartupOptions::default(), b"[JIM]\n");
        assert!(
            !defaults.retained_profile.yr_original_style,
            "unchecked Original YR Style selects the default RA2 look"
        );

        for value in ["yes", "no"] {
            let ignored = load_snapshot(
                &RetailStartupOptions::default(),
                format!("[JIM]\nRA2Look={value}\n").as_bytes(),
            );
            assert!(
                !ignored.retained_profile.yr_original_style,
                "RA2Look={value} must not affect the default"
            );
        }

        let explicit_new_key = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nYROriginalStyle=yes\n",
        );
        assert!(
            explicit_new_key.retained_profile.yr_original_style,
            "the YR-original preference must be read from its own key"
        );
    }

    #[test]
    fn ra2_mode_round_trips_and_keeps_the_yr_original_style_choice() {
        let on = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nRA2Mode=yes\nYROriginalStyle=yes\n",
        )
        .retained_profile;
        assert!(on.ra2_mode);
        let output = String::from_utf8(on.transform_settings(b"[JIM]\n")).unwrap();
        assert!(output.contains("RA2Mode=yes"), "{output}");
        assert!(output.contains("YROriginalStyle=yes"), "{output}");
    }

    #[test]
    fn movie_subtitle_outline_defaults_off_and_round_trips() {
        let default = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nFullScreen=yes\n",
        )
        .retained_profile;
        assert!(!default.movie_subtitle_outline);

        let on = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nMovieSubtitleOutline=yes\n",
        )
        .retained_profile;
        assert!(on.movie_subtitle_outline);
        let output = String::from_utf8(on.transform_settings(b"[JIM]\n")).unwrap();
        assert!(
            output.contains("MovieSubtitleOutline=yes"),
            "the option must be saved under its own key: {output}"
        );
    }

    #[test]
    fn save_compression_defaults_off_and_round_trips_from_the_profile() {
        let off = load_snapshot(&RetailStartupOptions::default(), b"[JIM]\n").retained_profile;
        assert!(!off.save_compression);
        let explicit_off = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nSaveCompression=no\n",
        )
        .retained_profile;
        assert!(!explicit_off.save_compression);
        let on = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nSaveCompression=yes\n",
        )
        .retained_profile;
        assert!(on.save_compression);
        let output = String::from_utf8(on.transform_settings(b"[JIM]\n")).unwrap();
        assert!(output.contains("SaveCompression=yes"), "{output}");
    }

    #[test]
    fn saving_removes_ra2_look_and_preserves_other_profile_bytes() {
        let profile = RetailOptionsProfile {
            yr_original_style: true,
            ..RetailOptionsProfile::default()
        };
        let input = b"[JIM]\r\n; retain this comment\r\nFullScreen=yes\r\nRA2Look=no ; remove this whole line\r\nUnknownSetting=keep\r\n[other]\nRA2Look=keep in another section\n[jim]\nra2look=yes\nShiftQueue=yes";
        let output = String::from_utf8(profile.transform_settings(input)).unwrap();

        assert_eq!(output.matches("RA2Look=").count(), 1, "{output}");
        assert!(!output.contains("ra2look="), "{output}");
        assert!(
            output.contains("YROriginalStyle=yes\r\n"),
            "new preference should be saved: {output}"
        );
        assert!(
            output.contains("; retain this comment\r\nFullScreen=no\r\nUnknownSetting=keep\r\n"),
            "keep the comment and unknown key while the modeled setting uses the profile: {output}"
        );
        assert!(
            output.contains("[other]\nRA2Look=keep in another section\n"),
            "only the JIM key should be removed: {output}"
        );
    }

    #[test]
    fn shift_queue_count_is_clamped_at_both_ends() {
        for (ini, expected) in [
            ("[JIM]\nShiftQueueCount=0\n", 1),
            ("[JIM]\nShiftQueueCount=-4\n", 1),
            ("[JIM]\nShiftQueueCount=nonsense\n", 1),
            ("[JIM]\nShiftQueueCount=1\n", 1),
            ("[JIM]\nShiftQueueCount=30\n", 30),
            ("[JIM]\nShiftQueueCount=31\n", 30),
            ("[JIM]\nShiftQueueCount=99999\n", 30),
        ] {
            let load = load_snapshot(&RetailStartupOptions::default(), ini.as_bytes());
            assert_eq!(load.retained_profile.shift_queue_count, expected, "{ini:?}");
        }

        let absent = load_snapshot(
            &RetailStartupOptions::default(),
            b"[JIM]\nFullScreen=yes\n",
        );
        assert_eq!(
            absent.retained_profile.shift_queue_count,
            DEFAULT_SHIFT_QUEUE_COUNT
        );
    }

    #[test]
    fn formatted_sections_have_native_order_and_lexical_shape() {
        let profile = RetailOptionsProfile {
            auto_scroll: true,
            tooltips: false,
            voice_volume: 0.7,
            ..RetailOptionsProfile::default()
        };
        let formatted = profile.formatted_sections();
        assert_eq!(
            formatted
                .options
                .iter()
                .map(|pair| pair.0)
                .collect::<Vec<_>>(),
            vec![
                "GameSpeed",
                "Difficulty",
                "CampDifficulty",
                "ScrollMethod",
                "ScrollRate",
                "AutoScroll",
                "DetailLevel",
                "SidebarCameoText",
                "UnitActionLines",
                "ShowHidden",
                "ToolTips",
            ]
        );
        assert_eq!(
            formatted
                .video
                .iter()
                .map(|pair| pair.0)
                .collect::<Vec<_>>(),
            vec!["ScreenWidth", "ScreenHeight", "StretchMovies"]
        );
        assert_eq!(
            formatted
                .audio
                .iter()
                .map(|pair| pair.0)
                .collect::<Vec<_>>(),
            vec![
                "SoundVolume",
                "VoiceVolume",
                "ScoreVolume",
                "IsScoreRepeat",
                "IsScoreShuffle",
                "SoundLatency",
                "InGameMusic",
            ]
        );
        assert_eq!(formatted.options[5].1, "yes");
        assert_eq!(formatted.options[10].1, "no");
        assert_eq!(formatted.audio[1].1, "0.700000");
        assert!(
            formatted
                .video
                .iter()
                .all(|(key, _)| !key.starts_with("Allow"))
        );
    }

    #[test]
    fn profile_commit_is_one_write_and_preserves_unowned_bytes() {
        let input = b"; retail profile\r\n\
[Options]\r\n\
GameSpeed=0\r\nDifficulty=1\r\nCampDifficulty=0\r\nScrollMethod=0\r\n\
ScrollRate=4\r\nAutoScroll=yes\r\nDetailLevel=2\r\nSidebarCameoText=yes\r\n\
UnitActionLines=yes\r\nShowHidden=no\r\nToolTips=yes\r\nUnknownOption=keep\r\n\
[Video]\r\nScreenWidth=640\r\nScreenHeight=480\r\nStretchMovies=no\r\n\
[Audio]\r\nSoundVolume=0.700000\r\nVoiceVolume=0.800000\r\nScoreVolume=0.600000\r\n\
IsScoreRepeat=no\r\nIsScoreShuffle=no\r\nSoundLatency=9\r\nInGameMusic=yes\r\n\
[Network]\r\nNetID=ffff,ffff,ffff,\r\n\
[Player]\r\nName=Jos\xe9\r\n\
[Skirmish]\r\nCredits=10000\r\n";
        let profile = RetailOptionsProfile {
            game_speed: 3,
            scroll_rate: 2,
            tooltips: false,
            screen_width: 1280,
            screen_height: 720,
            sound_volume: 0.25,
            voice_volume: 0.75,
            score_volume: 0.5,
            ..RetailOptionsProfile::default()
        };
        let reads = Cell::new(0);
        let writes = Cell::new(0);
        let written = RefCell::new(None::<Vec<u8>>);
        let root = Path::new("C:/retail");

        profile
            .commit_settings_with(
                root,
                |path| {
                    reads.set(reads.get() + 1);
                    assert_eq!(path, root.join(profile_file::FILENAME));
                    Ok(input.to_vec())
                },
                |path, bytes| {
                    writes.set(writes.get() + 1);
                    assert_eq!(path, root.join(profile_file::FILENAME));
                    written.replace(Some(bytes.to_vec()));
                    Ok(())
                },
            )
            .unwrap();

        assert_eq!(reads.get(), 1);
        assert_eq!(writes.get(), 1);
        let output = written.borrow();
        let output = output.as_ref().unwrap();
        let parsed = IniFile::from_bytes(output).unwrap();
        let formatted = profile.formatted_sections();
        for (section_name, values) in [
            (OPTIONS_SECTION, formatted.options.as_slice()),
            (VIDEO_SECTION, formatted.video.as_slice()),
            (AUDIO_SECTION, formatted.audio.as_slice()),
            (NETWORK_SECTION, formatted.network.as_slice()),
            (JIM_SECTION, formatted.jim.as_slice()),
        ] {
            let section = parsed.section(section_name).unwrap();
            for (key, expected) in values {
                assert_eq!(
                    section.get_for_test(key),
                    (!expected.is_empty()).then_some(expected.as_str()),
                    "{section_name}/{key}"
                );
            }
        }
        assert!(
            output
                .windows(b"ToolTips=no\r\n".len())
                .any(|w| w == b"ToolTips=no\r\n")
        );
        assert!(
            output
                .windows(b"VoiceVolume=0.750000\r\n".len())
                .any(|w| w == b"VoiceVolume=0.750000\r\n")
        );
        assert!(
            output
                .windows(b"UnknownOption=keep\r\n".len())
                .any(|w| w == b"UnknownOption=keep\r\n")
        );

        assert!(
            output
                .windows(b"[Network]\r\nNetID=ffcf,ffdf,ffcf,\r\n".len())
                .any(|w| w == b"[Network]\r\nNetID=ffcf,ffdf,ffcf,\r\n")
        );
        assert!(
            output
                .windows(b"[Player]\r\nName=Jos\xe9\r\n".len())
                .any(|w| w == b"[Player]\r\nName=Jos\xe9\r\n")
        );
        assert!(
            output
                .windows(b"[Skirmish]\r\nCredits=10000\r\n".len())
                .any(|w| w == b"[Skirmish]\r\nCredits=10000\r\n")
        );
        assert!(
            !output
                .windows("AllowHiResModes".len())
                .any(|w| w == b"AllowHiResModes")
        );
        assert!(
            !output
                .windows("AllowModeToggle".len())
                .any(|w| w == b"AllowModeToggle")
        );
        assert!(
            !output
                .windows("AllowVRAMSidebar".len())
                .any(|w| w == b"AllowVRAMSidebar")
        );
    }

    #[test]
    fn unreadable_existing_profile_aborts_without_a_write() {
        let writes = Cell::new(0);
        let result = RetailOptionsProfile::default().commit_settings_with(
            Path::new("C:/retail"),
            |_| Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked")),
            |_, _| {
                writes.set(writes.get() + 1);
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(writes.get(), 0);
    }

    #[test]
    fn missing_profile_is_created_as_one_complete_snapshot() {
        let writes = Cell::new(0);
        let written = RefCell::new(Vec::new());
        RetailOptionsProfile::default()
            .commit_settings_with(
                Path::new("C:/retail"),
                |_| Err(io::Error::new(io::ErrorKind::NotFound, "missing")),
                |_, bytes| {
                    writes.set(writes.get() + 1);
                    written.replace(bytes.to_vec());
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(writes.get(), 1);
        let output = String::from_utf8(written.into_inner()).unwrap();
        assert!(output.starts_with("[Options]\r\nGameSpeed=3\r\n"));
        assert!(output.contains("[Video]\r\nScreenWidth=-1\r\n"));
        assert!(output.contains("[Audio]\r\nSoundVolume=0.700000\r\n"));
    }

    #[test]
    fn movie_list_uses_each_editions_title_and_movie_for_legacy_progress() {
        use MovieCatalog::{RedAlert2, YurisRevenge};

        let profile = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Network]\nNetID=ffce,ffdf,ffce,\n",
        )
        .retained_profile;
        let rows = profile.unlocked_movies(RedAlert2);
        let names: Vec<_> = rows
            .iter()
            .map(|row| (row.file, row.label_key, row.cd))
            .collect();
        assert_eq!(
            names,
            [
                ("A00_F00E", "Name:IntroMovie", -1),
                ("S01_F00e", "Name:Sov01", 1),
                ("A01_F00e", "Name:All01", 0),
            ]
        );
        assert_eq!(
            profile.unlocked_movies(YurisRevenge)[2].label_key,
            "Name:All01MD"
        );

        let imported = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Network]\nNetID=ffce,ffcd,ffdf,ffcf,\n",
        )
        .retained_profile;
        assert_eq!(
            imported.unlocked_movies(RedAlert2).last().unwrap().file,
            "S12_F00e"
        );
        assert_eq!(imported.unlocked_movies(YurisRevenge).len(), 1);
    }

    #[test]
    fn late_ra2_movies_survive_restart_and_unlock_only_their_own_campaign() {
        use MovieCatalog::{RedAlert2, YurisRevenge};
        let startup = RetailStartupOptions::default();
        let mut profile = RetailOptionsProfile::default();
        profile.note_movie_played(YurisRevenge, "a08_f00e");
        profile.note_movie_played(RedAlert2, "s12_f00e");
        profile.note_movie_played(RedAlert2, "a09_f00e");
        let saved = profile.transform_settings(b"");
        let reloaded = load_snapshot(&startup, &saved).retained_profile;
        let ra2 = reloaded.unlocked_movies(RedAlert2);
        assert_eq!(ra2.len(), 1 + 12 + 9);
        assert_eq!(
            (ra2[12].file, ra2[12].label_key),
            ("S12_F00e", "Name:Sov12")
        );
        assert_eq!(
            (ra2[21].file, ra2[21].label_key),
            ("A09_F00e", "Name:All09")
        );
        let yr = reloaded.unlocked_movies(YurisRevenge);
        assert_eq!(yr.len(), 1 + 8);
        assert_eq!(yr[8].label_key, "Name:AllFinalMovie");
    }

    #[test]
    fn net_id_decodes_movie_progress_like_read_from_ini() {
        let progress = |soviet, allied| MovieProgress { soviet, allied };
        let decode_net_id = |raw: Option<&str>| {
            let mut network = IniSection::new(NETWORK_SECTION.to_string());
            if let Some(raw) = raw {
                network.set("NetID", raw);
            }
            decode_net_id(&network, "NetID", MovieCatalog::YurisRevenge)
        };

        assert_eq!(decode_net_id(Some("ffcf,ffdf,ffcf,")), progress(-1, -1));
        assert_eq!(decode_net_id(Some("ffff,ffff,ffff,")), progress(-1, -1));
        assert_eq!(decode_net_id(None), progress(-1, -1));

        assert_eq!(decode_net_id(Some("ffcc,ffdf,ffce,")), progress(2, 0));

        assert_eq!(decode_net_id(Some("ffdf,ffc8,ffdf,ffdf,")), progress(6, -1));

        assert_eq!(decode_net_id(Some("ffc6,ffdf,ffc7,")), progress(-1, 7));
    }

    #[test]
    fn net_id_encodes_like_write_to_ini_and_round_trips() {
        assert_eq!(encode_net_id(MovieProgress::default()), "ffcf,ffdf,ffcf,");
        for soviet in -1..8 {
            for allied in -1..8 {
                let value = MovieProgress { soviet, allied };
                let mut network = IniSection::new(NETWORK_SECTION.to_string());
                network.set("NetID", &encode_net_id(value));
                assert_eq!(
                    decode_net_id(&network, "NetID", MovieCatalog::YurisRevenge),
                    value
                );
            }
        }
    }

    #[test]
    fn detailed_eva_text_defaults_off_and_round_trips_through_the_jim_section() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .detailed_eva_text
        );
        let input = b"[JIM]\nDetailedEvaText=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.detailed_eva_text);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .detailed_eva_text
        );
        profile.detailed_eva_text = false;
        let written = profile.transform_settings(&written);
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .detailed_eva_text
        );
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn convenience_help_defaults_off_and_round_trips_through_the_jim_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").convenience_help);
        let mut profile = read(b"[JIM]\nConvenienceHelp=yes\nUnowned=keep\n");
        assert!(profile.convenience_help);
        let written = profile.transform_settings(b"[JIM]\nConvenienceHelp=yes\nUnowned=keep\n");
        assert!(read(&written).convenience_help);
        profile.convenience_help = false;
        let written = profile.transform_settings(&written);
        assert!(!read(&written).convenience_help);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn building_production_queue_defaults_off_and_round_trips_through_the_jim_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").building_production_queue);
        let mut profile = read(b"[JIM]\nBuildingProductionQueue=yes\nUnowned=keep\n");
        assert!(profile.building_production_queue);
        let written =
            profile.transform_settings(b"[JIM]\nBuildingProductionQueue=yes\nUnowned=keep\n");
        assert!(read(&written).building_production_queue);
        profile.building_production_queue = false;
        let written = profile.transform_settings(&written);
        assert!(!read(&written).building_production_queue);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn compact_super_timers_defaults_off_and_round_trips_through_the_jim_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").compact_super_timers);
        let mut profile = read(b"[JIM]\nCompactSuperTimers=yes\n");
        assert!(profile.compact_super_timers);
        profile.compact_super_timers = false;
        let written = profile.transform_settings(b"[JIM]\nCompactSuperTimers=yes\n");
        assert!(!read(&written).compact_super_timers);
    }

    #[test]
    fn superweapon_building_timers_defaults_off_and_round_trips_through_the_jim_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").superweapon_building_timers);
        let mut profile = read(b"[JIM]\nSuperweaponBuildingTimers=yes\n");
        assert!(profile.superweapon_building_timers);
        profile.superweapon_building_timers = false;
        let written = profile.transform_settings(b"[JIM]\nSuperweaponBuildingTimers=yes\n");
        assert!(!read(&written).superweapon_building_timers);
    }

    #[test]
    fn skirmish_checkboxes_default_off_and_round_trip_through_the_jim_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        let defaults = read(b"");
        assert!(!defaults.terrain_deformation && !defaults.skirmish_cheats);
        let mut profile = read(b"[JIM]\nTerrainDeformation=yes\n");
        assert!(profile.terrain_deformation);
        assert!(!profile.skirmish_cheats);
        profile.skirmish_cheats = true;
        let written = profile.transform_settings(b"");
        let enabled = read(&written);
        assert!(enabled.terrain_deformation && enabled.skirmish_cheats);
        profile.terrain_deformation = false;
        profile.skirmish_cheats = false;
        let disabled = read(&profile.transform_settings(&written));
        assert!(!disabled.terrain_deformation && !disabled.skirmish_cheats);
    }
}
