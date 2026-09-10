use std::path::Path;

use anyhow::Context;

use crate::app::frontend::startup_options::{RetailStartupOptions, ScreenSize};
use crate::app::persistence::options_profile::{RetailOptionsLoad, RetailOptionsProfile};

use super::{
    ActiveEventLoop, App, AppState, Arc, AssetManager, BTreeMap, BasicSection, BatchRenderer,
    BitFont, GameConfig, GameScreen, GpuContext, HashMap, HouseRoster, Instant, PhysicalSize,
    PlatformState, RandomMapGenerationRetention, Result, SidebarChromeLayoutSpec, SidebarTab,
    StartupAudioDisposition, Window, WindowAttributes,
};
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use super::{MusicPlayer, SfxPlayer};
use crate::map::scenario_sources;

pub(super) enum WindowHost<'a> {
    Loop(&'a ActiveEventLoop),
    Headless { size: (u32, u32) },
}

impl WindowHost<'_> {
    fn event_loop(&self) -> Option<&ActiveEventLoop> {
        match self {
            Self::Loop(event_loop) => Some(event_loop),
            Self::Headless { .. } => None,
        }
    }

    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser has no headless run")
    )]
    fn headless_size(&self) -> Option<(u32, u32)> {
        match self {
            Self::Loop(_) => None,
            Self::Headless { size } => Some(*size),
        }
    }
}

pub(super) enum InitializationStep {
    Pending(InitializationJob),
    Ready(Box<AppState>, Vec<winit::event::WindowEvent>),
}

pub(super) struct InitializationJob {
    window: super::state::PlatformWindow,
    resume: Box<dyn FnOnce() -> Result<InitializationStep>>,
    deferred_window_events: Vec<winit::event::WindowEvent>,
    resume_admitted: bool,

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    gpu_ready: Option<std::rc::Rc<std::cell::Cell<bool>>>,
}

impl InitializationStep {

    pub(super) fn finish_synchronously(mut self) -> Result<Self> {
        loop {
            match self {
                Self::Pending(job) => self = job.advance()?,
                ready => return Ok(ready),
            }
        }
    }

    fn pending(
        window: super::state::PlatformWindow,
        resume: impl FnOnce() -> Result<Self> + 'static,
    ) -> Result<Self> {
        Ok(Self::Pending(InitializationJob {
            window,
            resume: Box::new(resume),
            deferred_window_events: Vec::new(),
            resume_admitted: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            gpu_ready: None,
        }))
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl InitializationStep {
    fn pending_gpu(
        window: Arc<Window>,
        gpu: impl std::future::Future<Output = Result<GpuContext>> + 'static,
        resume: impl FnOnce(GpuContext) -> Result<Self> + 'static,
    ) -> Result<Self> {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        let result = Rc::new(RefCell::new(None));
        let ready = Rc::new(Cell::new(false));
        let (output, complete, wake) = (result.clone(), ready.clone(), window.clone());
        wasm_bindgen_futures::spawn_local(async move {
            *output.borrow_mut() = Some(gpu.await);
            complete.set(true);
            wake.request_redraw();
        });
        Ok(Self::Pending(InitializationJob {
            window: super::state::PlatformWindow::Winit(window),
            resume: Box::new(move || {
                resume(
                    result
                        .borrow_mut()
                        .take()
                        .expect("GPU completion admitted")?,
                )
            }),
            deferred_window_events: Vec::new(),
            resume_admitted: false,
            gpu_ready: Some(ready),
        }))
    }
}

impl InitializationJob {
    pub(super) fn admit_event_loop_turn(&mut self) {
        self.resume_admitted = true;
    }

    pub(super) fn may_resume(&self) -> bool {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if self.gpu_ready.as_ref().is_some_and(|ready| !ready.get()) {
            return false;
        }
        self.resume_admitted
    }

    pub(super) fn defer_window_event(&mut self, event: winit::event::WindowEvent) {
        self.deferred_window_events.push(event);
    }

    pub(super) fn window_id(&self) -> winit::window::WindowId {
        self.window.id()
    }
    pub(super) fn advance(self) -> Result<InitializationStep> {
        let step = (self.resume)()?;
        Ok(match step {
            InitializationStep::Pending(mut next) => {
                next.deferred_window_events = self.deferred_window_events;
                InitializationStep::Pending(next)
            }
            InitializationStep::Ready(state, mut events) => {
                let mut deferred = self.deferred_window_events;
                deferred.append(&mut events);
                InitializationStep::Ready(state, deferred)
            }
        })
    }
}

fn startup_window_projection(
    profile_screen: ScreenSize,
    capture_dimensions: Option<(u32, u32)>,
) -> (u32, u32, bool) {
    capture_dimensions.map_or(
        (profile_screen.width, profile_screen.height, true),
        |(width, height)| (width, height, false),
    )
}

#[cfg(windows)]
fn black_window_background(window: &Window, black: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, SetClassLongPtrW};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as *mut std::ffi::c_void;

    unsafe {
        let brush = if black {
            GetStockObject(BLACK_BRUSH) as isize
        } else {
            0
        };
        SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush);
    }
}

#[derive(Debug, Default)]
pub(crate) struct StartupFiles {

    pub(crate) config_file: Option<std::path::PathBuf>,

    pub(crate) problem: Option<StartupProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartupProblem {

    ConfigFile,

    Settings(Option<std::path::PathBuf>),
}

impl StartupProblem {

    pub(crate) fn of_config_load(error: &anyhow::Error) -> Self {
        if error
            .downcast_ref::<crate::util::config::ConfigFileError>()
            .is_some()
        {
            Self::ConfigFile
        } else {
            Self::Settings(None)
        }
    }
}

fn startup_asset_or_error<T>(result: Result<T>, error: &mut Option<String>) -> Option<T> {
    match result {
        Ok(asset) => Some(asset),
        Err(err) => {

            log::warn!("{err:#}");
            error.get_or_insert_with(|| describe_startup_error(&err));
            None
        }
    }
}

pub(super) fn describe_startup_error(err: &anyhow::Error) -> String {
    use crate::assets::error::AssetError;

    let mut parts: Vec<String> = Vec::new();
    for cause in err.chain() {
        let part = if let Some(asset) = cause.downcast_ref::<AssetError>() {
            match asset {
                AssetError::Io(io) => describe_io_error(io),
                AssetError::AssetNotFound { name } => {
                    crate::i18n::tr_fill("JIM:StartupAssetNotFound", &[("file", name)])
                }
                other => other.to_string(),
            }
        } else if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            describe_io_error(io)
        } else {
            cause.to_string()
        };

        if parts.last() != Some(&part) {
            parts.push(part);
        }
    }
    parts.join(": ")
}

fn describe_io_error(err: &std::io::Error) -> String {
    use std::io::ErrorKind;

    let text = crate::i18n::tr(match err.kind() {
        ErrorKind::NotFound => "JIM:IoNotFound",
        ErrorKind::PermissionDenied => "JIM:IoPermissionDenied",
        ErrorKind::AlreadyExists => "JIM:IoAlreadyExists",
        ErrorKind::InvalidData => "JIM:IoInvalidData",
        ErrorKind::InvalidInput => "JIM:IoInvalidInput",
        ErrorKind::UnexpectedEof => "JIM:IoTruncated",
        ErrorKind::WouldBlock => "JIM:IoInUse",
        _ => "JIM:IoUnreadable",
    });
    match err.raw_os_error() {
        Some(code) => crate::i18n::tr_fill("JIM:IoOsError", &[("text", &text), ("code", &code)]),
        None => text,
    }
}

fn select_startup_options_load<LoadProfile>(
    capture_dimensions: Option<(u32, u32)>,
    startup_options: &RetailStartupOptions,
    ra2_dir: Option<&Path>,
    load_profile: LoadProfile,
) -> RetailOptionsLoad
where
    LoadProfile: FnOnce(&Path, &RetailStartupOptions) -> RetailOptionsLoad,
{
    if capture_dimensions.is_some() {
        RetailOptionsLoad::without_settings(&RetailStartupOptions::default())
    } else if let Some(ra2_dir) = ra2_dir {
        load_profile(ra2_dir, startup_options)
    } else {
        RetailOptionsLoad::without_settings(startup_options)
    }
}

trait StartupAudioProfileOperations {
    fn set_sound_volume(&mut self, volume: f64);
    fn set_voice_volume(&mut self, volume: f64);
    fn set_score_volume(&mut self, volume: f32);
    fn set_score_repeat_shuffle(&mut self, repeat: bool, shuffle: bool);
}

impl StartupAudioProfileOperations for crate::app::audio_runtime::AppAudioRuntime {
    fn set_sound_volume(&mut self, volume: f64) {
        crate::app::audio_runtime::AppAudioRuntime::set_sound_volume(self, volume);
    }

    fn set_voice_volume(&mut self, volume: f64) {
        crate::app::audio_runtime::AppAudioRuntime::set_voice_volume(self, volume);
    }

    fn set_score_volume(&mut self, volume: f32) {
        crate::app::audio_runtime::AppAudioRuntime::set_score_volume(self, volume);
    }

    fn set_score_repeat_shuffle(&mut self, repeat: bool, shuffle: bool) {
        self.theme.set_score_options(repeat, shuffle);
    }
}

fn apply_startup_audio_profile(
    profile: &RetailOptionsProfile,
    operations: &mut impl StartupAudioProfileOperations,
) {

    operations.set_sound_volume(f64::from(profile.sound_volume));
    operations.set_voice_volume(f64::from(profile.voice_volume));
    operations.set_score_volume(profile.score_volume);
    operations.set_score_repeat_shuffle(profile.is_score_repeat, profile.is_score_shuffle);
}

impl App {

    pub(super) fn initialize(
        host: WindowHost<'_>,
        capture_dimensions: Option<(u32, u32)>,
        headquarters_capture: bool,
        startup_options: RetailStartupOptions,
        external_launch: bool,
        replay_retail_directory: Option<&Path>,

        hidden_spawn_window: bool,
        mod_switch: Option<&crate::app::mods::ModSwitch>,

        spawn_ares: Option<crate::util::ares_launch::AresSetting>,
    ) -> Result<InitializationStep> {

        let mut main_menu_shell_error = None;
        let mut personal_rules = crate::rules::personal_rules::PersonalRules::default();
        let mut startup_problem = None;
        let game_config = GameConfig::load()
            .and_then(|config| match replay_retail_directory {
                Some(directory) => config.with_retail_directory(directory.to_owned()),
                None => Ok(config),
            })
            .inspect_err(|error| startup_problem = Some(StartupProblem::of_config_load(error)))
            .and_then(|config| {
                if capture_dimensions.is_none() {
                    let imported =
                        crate::app::persistence::profile_file::import_legacy(&config.paths);
                    if let Err(error) = imported {
                        startup_problem = Some(StartupProblem::Settings(Some(
                            config.paths.settings_dir().to_owned(),
                        )));
                        return Err(anyhow::Error::new(error).context(crate::i18n::tr_fill(
                            "JIM:CannotPrepareFile",
                            &[("file", &"JIM.INI")],
                        )));
                    }
                }
                Ok(config)
            });
        let mut game_config = startup_asset_or_error(game_config, &mut main_menu_shell_error);
        if let Some(config) = &game_config {
            let maps_dir = config.paths.downloaded_maps_dir();
            #[cfg(not(target_arch = "wasm32"))]
            if let Err(error) = crate::map::installed::install_native_map(&maps_dir) {
                log::warn!(
                    "Could not install {} in {}: {error}",
                    crate::map::installed::SABLELINE_MAP,
                    maps_dir.display()
                );
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if crate::app::app_bundle::package_path().is_some()
                && let Err(error) =
                    crate::assets::ice_pack::install_editor_files(config.paths.settings_dir())
            {
                log::warn!("Could not copy the installed terrain files for the map editor: {error}");
            }
            crate::map::source::set_downloaded_maps_dir(maps_dir);
            crate::render::locomotor_visual::set_high_terrain_building_lift(
                config.graphics.high_terrain_building_lift,
            );
        }
        let startup_files = StartupFiles {
            config_file: GameConfig::path(),
            problem: startup_problem,
        };
        let options_load = select_startup_options_load(
            capture_dimensions.filter(|_| !headquarters_capture),
            &startup_options,
            game_config
                .as_ref()
                .map(|config| config.paths.settings_dir()),
            RetailOptionsLoad::from_settings,
        );
        let profile_screen = crate::app::persistence::options_profile::player_launch_window_size(
            options_load.startup_shell_screen,
        );
        let options_profile = options_load.retained_profile;

        if let Some(config) = game_config.as_mut() {
            config.use_ra2_mode(
                options_profile.ra2_mode
                    && !cfg!(all(target_arch = "wasm32", target_os = "unknown")),
            );
        }
        if crate::util::ra2_launch::enabled() {
            log::info!("RA2 mode for this start");
        }
        personal_rules.set_terrain_deformation(options_profile.terrain_deformation);
        personal_rules.set_superweapon_limit(i32::from(options_profile.superweapon_limit));
        personal_rules.set_building_production_queue(options_profile.building_production_queue);

        let ares_setting = spawn_ares.unwrap_or(options_profile.ares);
        if ares_setting != crate::util::ares_launch::AresSetting::Auto {
            log::info!("Ares setting for this start: {}", ares_setting.ini_value());
        }

        let kratos_setting = options_profile.kratos;
        if kratos_setting != crate::util::kratos_launch::KratosSetting::Auto {
            log::info!(
                "Kratos setting for this start: {}",
                kratos_setting.ini_value()
            );
        }

        let npatch_setting = options_profile.npatch;
        if npatch_setting != crate::util::npatch_launch::NpatchSetting::Auto {
            log::info!(
                "NPatch setting for this start: {}",
                npatch_setting.ini_value()
            );
        }

        let chosen_language = options_profile.language.as_deref();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let browser_language = crate::web::browser_language_hint();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let chosen_language = chosen_language.or(browser_language.as_deref());
        crate::i18n::init(
            game_config
                .as_ref()
                .map(|config| config.paths.settings_dir()),
            chosen_language,
        );

        crate::i18n::set_show_string_keys(options_profile.show_string_keys);

        let mut mods = game_config
            .as_ref()
            .map(|config| {
                crate::app::mods::begin(&config.paths, mod_switch, capture_dimensions.is_some())
            })
            .unwrap_or_default();
        let base_ini = game_config
            .as_ref()
            .map(|config| config.ini.clone())
            .unwrap_or_default();
        let (resources, ares_setting, kratos_setting) = mods.select_resources(
            &base_ini,
            startup_options.media_archive_mode,
            ares_setting,
            kratos_setting,
        );

        if capture_dimensions.is_none()
            && let Some(config) = &game_config
            && let Some(text) =
                crate::app::persistence::rules_profile::retire(config.paths.settings_dir())
        {
            mods.add_rules_file_notice(text);
        }
        crate::map::source::set_mod_dir(mods.dir().map(std::path::Path::to_owned));

        crate::render::hd_art::refresh_pack_available();
        let (window_width, window_height, window_visible) =
            startup_window_projection(profile_screen, capture_dimensions);
        let window_visible = window_visible && !hidden_spawn_window;
        let startup_audio =
            StartupAudioDisposition::for_audio_enabled(startup_options.audio_enabled);

        let capture = capture_dimensions.is_some();

        let inner_size: winit::dpi::Size = if capture {
            PhysicalSize::new(window_width, window_height).into()
        } else {
            winit::dpi::LogicalSize::new(window_width, window_height).into()
        };

        let displays = match (capture, host.event_loop()) {
            (false, Some(event_loop)) => {
                crate::app::display_target::current_displays_for(event_loop)
            }
            _ => Vec::new(),
        };
        let fullscreen = (!capture && !hidden_spawn_window && options_profile.full_screen)
            .then(|| super::display_target::fullscreen_for(&displays, &options_profile.display));

        let title = if capture {
            concat!("JIMAO hidden run ", env!("CARGO_PKG_VERSION"))
        } else {
            super::WINDOW_TITLE
        };

        let show_when_placed = cfg!(windows) && window_visible;
        let mut window_attrs: WindowAttributes = WindowAttributes::default()
            .with_title(title)
            .with_inner_size(inner_size)
            .with_resizable(!capture)
            .with_fullscreen(fullscreen)
            .with_visible(window_visible && !show_when_placed)
            .with_active(window_visible);

        if !capture {
            window_attrs = window_attrs.with_min_inner_size(winit::dpi::LogicalSize::new(640, 480));
        }

        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland as _;
            window_attrs = window_attrs.with_name("jimao", "jimao");
        }

        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::WindowAttributesExtMacOS;
            window_attrs = window_attrs
                .with_borderless_game(true)
                .with_titlebar_transparent(true)
                .with_theme(Some(winit::window::Theme::Dark));
        }

        let window_icon = super::window_icon::WindowIcon::bundled();
        if let Some(icon) = &window_icon {
            window_attrs = icon.apply(window_attrs);
        }

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            use winit::platform::web::WindowAttributesExtWebSys;
            window_attrs = window_attrs.with_canvas(Some(crate::web::canvas()));
        }
        let window: Option<Arc<Window>> = match host.event_loop() {
            Some(event_loop) => Some(Arc::new(event_loop.create_window(window_attrs)?)),
            None => None,
        };

        if let Some(window) = &window
            && !capture
            && !options_profile.full_screen
        {
            super::display_target::center_at_launch(window, &displays, &options_profile.display);
        }

        if let Some(window) = &window {
            window.set_cursor_visible(false);
            #[cfg(windows)]
            if show_when_placed {
                black_window_background(window, true);
                window.set_visible(true);
            }
            #[cfg(target_os = "macos")]
            {
                super::mac_title_bar::style(window);
                if let Some(icon) = &window_icon {
                    icon.set_dock_icon();
                }
            }
        }

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let named_api = options_profile.graphics_api.backend();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let first_backends = crate::app::persistence::startup_backend::backends(
            game_config
                .as_ref()
                .map(|config| config.paths.settings_dir()),
            named_api,
        );

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (gpu, backends) = {
            let mut backends = first_backends;
            loop {
                let created = match &window {
                    Some(window) => GpuContext::new(
                        window.clone(),
                        host.event_loop()
                            .expect("a created window came from an event loop")
                            .owned_display_handle(),
                        capture || hidden_spawn_window,
                        backends,
                        crate::app::persistence::startup_backend::starting,
                    ),
                    #[cfg(not(all(
                        feature = "wasm",
                        target_arch = "wasm32",
                        target_os = "unknown"
                    )))]
                    None => GpuContext::new_offscreen(
                        host.headless_size()
                            .unwrap_or((window_width, window_height)),
                        backends,
                    ),
                    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                    None => unreachable!("the browser always has a window"),
                };
                let error = match created {
                    Ok(gpu) => break (gpu, backends),
                    Err(error) => error,
                };
                let Some(next) = crate::app::persistence::startup_backend::after_failure(backends)
                else {
                    return Err(error);
                };
                log::warn!(
                    "No graphics adapter through {backends:?} ({error:#}); starting on {next:?}"
                );
                backends = next;
            }
        };

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(named) = named_api
            && backends != first_backends
            && !capture
            && !hidden_spawn_window
        {
            crate::app::system_dialog::report_graphics_api_refused(named, gpu.graphics_api());
        }

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(adapter) = gpu.software_renderer() {
            log::warn!(
                "{adapter} is a software renderer: no graphics card and driver qualified, so the processor draws and the game will be very slow"
            );
            if !capture && !hidden_spawn_window {
                crate::app::system_dialog::report_software_renderer(adapter);
            }
        }
        let quickplay_allowed = replay_retail_directory.is_none();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let pending = (
            window.clone().expect("the browser always has a window"),
            GpuContext::new_browser(
                window.clone().expect("the browser always has a window"),
                host.event_loop()
                    .expect("the browser always has an event loop")
                    .owned_display_handle(),
            ),
        );
        let platform_window = match window {
            Some(window) => super::state::PlatformWindow::Winit(window),
            None => super::state::PlatformWindow::headless(PhysicalSize::new(
                window_width,
                window_height,
            )),
        };
        let resume = move |gpu| {
            Self::initialize_with_gpu(
                gpu,
                platform_window,
                game_config,
                main_menu_shell_error,
                startup_files,
                personal_rules,
                mods,
                options_profile,
                startup_options,
                startup_audio,
                capture_dimensions,
                headquarters_capture,
                profile_screen,
                external_launch,
                quickplay_allowed,
                resources,
                ares_setting,
                kratos_setting,
                npatch_setting,
            )
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            InitializationStep::pending_gpu(pending.0, pending.1, resume)
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            resume(gpu)
        }
    }

    fn initialize_with_gpu(
        gpu: GpuContext,
        window: super::state::PlatformWindow,
        game_config: Option<GameConfig>,
        mut main_menu_shell_error: Option<String>,
        startup_files: StartupFiles,
        personal_rules: crate::rules::personal_rules::PersonalRules,
        mods: crate::app::mods::Mods,
        options_profile: RetailOptionsProfile,
        startup_options: RetailStartupOptions,
        startup_audio: StartupAudioDisposition,
        capture_dimensions: Option<(u32, u32)>,
        headquarters_capture: bool,
        launch_window_size: ScreenSize,
        external_launch: bool,
        quickplay_allowed: bool,
        resources: crate::util::mod_definition::ResourceConfig,
        ares_setting: crate::util::ares_launch::AresSetting,
        kratos_setting: crate::util::kratos_launch::KratosSetting,
        npatch_setting: crate::util::npatch_launch::NpatchSetting,
    ) -> Result<InitializationStep> {
        let batch_renderer: BatchRenderer = BatchRenderer::new(&gpu);
        let headquarters_art = Some(
            crate::app::frontend::headquarters_art::HeadquartersArt::load(&gpu, &batch_renderer)
                .context("could not initialize the command headquarters")?,
        );
        let battle_hud_art =
            crate::render::battle_hud_art::BattleHudAtlas::load(&gpu, &batch_renderer, None)
                .context("could not initialize the JIMAO battle HUD")?;
        let status_screen_fill = batch_renderer.create_texture(&gpu, &[255; 4], 1, 1);
        let status_card_glow =
            crate::app::frontend::status_screen::build_button_glow(&gpu, &batch_renderer);
        let mut terrain_draw_renderer = crate::render::terrain_draw::TerrainDrawRenderer::new(
            &gpu.device,
            &gpu.queue,
            gpu.surface_format,
            &batch_renderer,
        );
        terrain_draw_renderer.generate_ion_blast_frames(&gpu.device, &gpu.queue);
        terrain_draw_renderer.set_gpu_timer(gpu.timer.clone());
        if gpu.shared_memory_graphics() {
            terrain_draw_renderer.set_passes_per_submission(
                crate::render::terrain_draw::SHARED_MEMORY_PASSES_PER_SUBMISSION,
            );
        }
        let combat_light_renderer = crate::render::combat_light::CombatLightRenderer::new(&gpu);
        let performance_overlay =
            crate::app::diagnostics::performance_overlay::PerformanceOverlay::new(
                &gpu,
                &batch_renderer,
            );
        let window_ui =
            crate::app::presentation::window_ui::WindowUi::new(&gpu.device, &batch_renderer);
        let depth_view: wgpu::TextureView = gpu.create_depth_texture();
        let shell_surface_presenter =
            crate::render::shell_surface_present::ShellSurfacePresenter::new(&gpu)?;
        let input_delay_ticks: u64 = game_config
            .as_ref()
            .map(|cfg| u64::from(cfg.gameplay.input_delay_ticks))
            .unwrap_or_else(|| u64::from(crate::util::config::default_input_delay_ticks()));
        let sidebar_layout_spec = SidebarChromeLayoutSpec::stock();
        let mut startup_asset_manager = game_config.as_ref().and_then(|config| {
            startup_asset_or_error(
                AssetManager::with_mod_and_ares(
                    &config.paths.ra2_dir,
                    mods.dir(),
                    startup_options.media_archive_mode,
                    ares_setting,
                    &resources.archives,
                )
                .and_then(|assets| assets.with_resource_config(&resources))
                    .with_context(|| crate::i18n::tr("JIM:CannotLoadArchives")),
                &mut main_menu_shell_error,
            )
        });

        if let Some(assets) = &mut startup_asset_manager {
            assets.set_kratos_setting(kratos_setting);
            assets.set_npatch_setting(npatch_setting);
            assets.open_for_play();
        }

        let mut frontend_seed_clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
        let frontend_seed = crate::app::match_bootstrap::read_match_seed(&mut frontend_seed_clock);

        let startup_csf = startup_asset_manager.as_ref().and_then(|assets| {
            startup_asset_or_error(
                crate::app::loading::init::load_csf(assets),
                &mut main_menu_shell_error,
            )
        });
        #[cfg(windows)]
        let retail_setup_required = startup_asset_manager.is_none() || startup_csf.is_none();
        let startup_fnt = startup_asset_manager
            .as_ref()
            .and_then(crate::render::shell_ui_style_assets::load_game_font);
        let bit_font = match startup_fnt.as_ref() {
            Some(fnt) => BitFont::from_fnt(&gpu.device, &gpu.queue, &batch_renderer, fnt),
            None => BitFont::without_fnt(&gpu.device, &gpu.queue, &batch_renderer),
        };
        let outcome_banner_art = startup_asset_manager.as_ref().and_then(|assets| {
            crate::app::presentation::outcome_banner::OutcomeBannerArt::build(
                &gpu,
                &batch_renderer,
                assets,
            )
        });

        #[cfg(windows)]
        if let Some(window) = window.as_winit() {
            black_window_background(window, false);
        }
        if external_launch {
            log::info!("External launch: process-start splash skipped");
        }
        InitializationStep::pending(window.clone(), move || {

            let mut process_assets = crate::app::process_assets::ProcessAssets::new(
                startup_options.media_archive_mode,
                startup_audio.load_audio_indices,
            )
            .with_resources(resources)
            .with_mod_name(mods.active.as_ref().map(|active| active.folder.clone()))
            .with_personal_rules(personal_rules)
            .with_ares_setting(ares_setting)
            .with_kratos_setting(kratos_setting)
            .with_npatch_setting(npatch_setting);
            process_assets.csf = startup_csf;
            let (startup_rules, startup_rules_projection) = startup_asset_manager
                .as_ref()
                .and_then(|assets| {
                    process_assets
                        .initialize_sources_if_needed(assets)
                        .map_err(|error| log::warn!("Startup sources unavailable: {error}"))
                        .ok()
                })
                .unwrap_or((None, None));

            InitializationStep::pending(window.clone(), move || {
                if let Some(assets) = startup_asset_manager.as_mut() {
                    match assets.register_neutral_archives() {
                        Ok(true) => {
                            log::info!("Registered retail neutral shell archives");
                        }
                        Ok(false) => {
                            log::warn!(
                                "Retail neutral shell archives are unavailable; shell presentation may fall back"
                            );
                        }
                        Err(err) => {
                            log::warn!("Could not register retail neutral shell archives: {err:#}");
                        }
                    }
                }
                let skirmish_shell_chrome = None;
                let skirmish_scenario_records =
                    match (startup_asset_manager.as_mut(), game_config.as_ref()) {
                        (Some(assets), Some(config)) => {
                            scenario_sources::list_skirmish_scenario_records_with_assets(
                                &config.paths.ra2_dir,
                                assets,
                                process_assets.csf.as_ref(),
                            )
                        }
                        _ => Ok(Vec::new()),
                    }
                    .unwrap_or_else(|err| {
                        log::warn!("Could not list Skirmish scenario records: {err:#}");
                        Vec::new()
                    });
                let skirmish_scenario_records = if skirmish_scenario_records.is_empty()
                    && startup_asset_manager
                        .as_ref()
                        .is_none_or(|assets| assets.client_install().is_none())
                {
                    scenario_sources::list_available_maps(startup_asset_manager.as_ref())
                        .unwrap_or_else(|err| {
                            log::warn!("Could not list fallback maps: {err:#}");
                            Vec::new()
                        })
                        .iter()
                        .enumerate()
                        .map(|(idx, map)| {
                            crate::map::skirmish_scenarios::SkirmishScenarioRecord::from_map_menu_entry(
                                idx, map,
                            )
                        })
                        .collect()
                } else {
                    skirmish_scenario_records
                };

                let scenario_catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(
                    skirmish_scenario_records,
                );
                let skirmish_modes = startup_asset_manager
                    .as_ref()
                    .and_then(|assets| {
                        match crate::skirmish_modes::skirmish_modes_from_assets(assets) {
                            Ok(modes) => Some(modes),
                            Err(err) => {
                                log::warn!("Could not load Skirmish mode roster: {err}");
                                None
                            }
                        }
                    })
                    .unwrap_or_default();
                if let Some(assets) = startup_asset_manager.as_ref() {
                    process_assets.install_native_ini_hashes(assets, &skirmish_modes);
                }
                let mut skirmish_shell_state =
                    crate::ui::skirmish_shell::SkirmishShellState::default();

                if let Some(rules_projection) = startup_rules_projection.as_ref() {
                    skirmish_shell_state.trackbar_bounds =
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::from_multiplayer_dialog_settings(
                    rules_projection,
                );

                    let dialog_options =
                        crate::sim::game_options::GameOptions::from_multiplayer_dialog_settings(
                            rules_projection,
                        );
                    skirmish_shell_state.apply_multiplayer_dialog_values(&dialog_options);
                }
                let skirmish_defaults =
                    crate::app::frontend::skirmish_session::skirmish_global_defaults(
                        &skirmish_shell_state,
                    );
                let multiplayer_shell_runtime =
                    crate::app::frontend::skirmish_session::MultiplayerShellRuntime::initialize(
                        frontend_seed.value,
                        &mut process_assets,
                        game_config
                            .as_ref()
                            .map(|config| config.paths.settings_dir()),
                        startup_asset_manager.as_ref(),
                        startup_rules.as_ref(),
                        skirmish_defaults,
                    );
                multiplayer_shell_runtime.hydrate_shell(
                    &mut skirmish_shell_state,
                    scenario_catalog.shell_maps(),
                    &skirmish_modes,
                );

                if let Some(profile_name) = game_config
                    .as_ref()
                    .and_then(|config| config.profile.player_name())
                {
                    skirmish_shell_state.player_name =
                        crate::ui::skirmish_shell::player_name_from_profile(profile_name);
                }
                crate::ui::skirmish_shell::repair_teams_for_selected_mode(
                    &mut skirmish_shell_state,
                    &skirmish_modes,
                );
                crate::ui::skirmish_shell::initialize_rows_for_selected_map(
                    &mut skirmish_shell_state,
                    scenario_catalog.shell_maps(),
                );

                let startup_software_cursor = startup_asset_manager.as_ref().and_then(|assets| {

                    let sizes = process_assets.native_rules().map_or(
                        crate::render::interface_picture::PictureSizes::None,
                        |rules| {
                            crate::render::interface_picture::PictureSizes::Ini(rules.fixed_art())
                        },
                    );
                    crate::render::cursor_atlas::build_software_cursor(
                        &gpu,
                        &batch_renderer,
                        assets,
                        sizes,
                    )
                });
                let hotkey_bindings = game_config.as_ref().map_or_else(
                    || crate::app::input::hotkeys::HotkeyBindings::from_ini_bytes(None),
                    |config| {
                        crate::app::persistence::keyboard::startup(
                            config.paths.settings_dir(),
                            startup_asset_manager
                                .as_ref()
                                .and_then(|assets| assets.get_archive_ref("KEYBOARDMD.INI")),
                        )
                    },
                );
                let startup_in_game_options =
                    crate::app::persistence::options::in_game_options_from_profile(
                        &options_profile,
                    );
                let mut startup_tooltips = crate::ui::tooltips::TooltipService::new();
                let mut startup_target_lines =
                    crate::app::presentation::target_lines::TargetLineState::default();
                crate::app::persistence::options::apply_presentation_option_gates(
                    &mut startup_target_lines,
                    &mut startup_tooltips,
                    &startup_in_game_options,
                );

                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let (music_player, sfx_player) = (
                    crate::web::take_music_output(),
                    crate::web::take_sfx_output(),
                );
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let music_player = startup_audio
                    .initialize_music_output
                    .then(|| MusicPlayer::on_output(&options_profile.audio_output))
                    .flatten();
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let sfx_player = startup_audio
                    .initialize_sfx_output
                    .then(|| SfxPlayer::on_output(&options_profile.audio_output))
                    .flatten();
                let launcher_audio_available =
                    crate::app::audio_runtime::derive_launcher_audio_available(
                        startup_options.audio_enabled,
                        music_player.is_some(),
                        sfx_player.is_some(),
                    );

                let custom_music = game_config
                    .as_ref()
                    .and_then(|config| crate::audio::custom_music::load(&config.paths.musics_dir()));
                let mut startup_theme = crate::audio::theme::ThemeRuntime::default();
                startup_theme.set_custom_music(custom_music);
                let mut startup_audio_runtime = crate::app::audio_runtime::AppAudioRuntime {
                    theme: startup_theme,
                    service_clock: crate::audio::arbiter::AudioServiceClock::default(),
                    music_player,
                    sfx_player,
                    launcher_audio_available,
                    theme_startup_suppressed: startup_options.theme_and_eva_quiet,
                    master_groups: Default::default(),
                    restore_muted: false,
                };
                if let Some(sfx) = startup_audio_runtime.sfx_player.as_mut() {
                    sfx.set_eva_quiet(startup_options.theme_and_eva_quiet);
                }
                if let Some(assets) = startup_asset_manager.as_ref() {
                    startup_audio_runtime.initialize_theme(assets);
                }

                if let Some(assets) = startup_asset_manager {
                    process_assets.return_from_loading(assets);
                }

                #[cfg(feature = "phobos")]
                let phobos_client = match game_config.as_ref() {
                    Some(config) if capture_dimensions.is_none() => {
                        crate::app::persistence::phobos_settings::read(config.paths.settings_dir())
                    }
                    _ => crate::app::persistence::phobos_settings::PhobosClientSettings::default(),
                };

                #[cfg(windows)]
                let game_data_setup = super::game_data_setup::GameDataSetup::new(
                    (game_config.is_some()
                        && startup_files.problem.is_none()
                        && !external_launch)
                        .then_some(startup_options.media_archive_mode),
                    retail_setup_required,
                );
                let mut state = AppState {
            platform: PlatformState::new(
                window,
                game_config,
                capture_dimensions.map(|(w, h)| PhysicalSize::new(w, h)),
                headquarters_capture,
                launch_window_size,
            ),
            match_state: crate::app::match_runtime::state::MatchState {
                campaign_names: Default::default(),
                session: Default::default(),
                network_failure: None,
                frame_stopped: false,
                jol_match: None,
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                direct_jol: Default::default(),
                #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
                direct_jol_web: Default::default(),
                startup: Default::default(),
                sim_runtime: Default::default(),
                input: crate::app::input::state::MatchInputState::new(hotkey_bindings),
                match_presentation: crate::app::presentation::state::MatchPresentationState {
                    sinking_waterlines: Default::default(),
                    voxel_images: Default::default(),
                    zshape_skips: Default::default(),
                    building_zshape: None,
                    power_bar_anim: crate::ui::sidebar::PowerBarAnimState::new(),
                    sidebar_gadget_state: crate::ui::sidebar::gadget_flash::SidebarGadgetState::new(
                    ),
                    in_game_chrome: Default::default(),
                    sidebar_projection: Default::default(),
                    active_sidebar_tab: SidebarTab::default_active_tab(),
                    sidebar_layout_spec,
                    match_layouts: crate::ui::match_layout::MatchLayoutFile::none(),
                    mod_layout_ini: None,
                    map_layout_parts: Vec::new(),
                    player_layout_text: Vec::new(),
                    layout_edit: None,
                    added_parts: Default::default(),
                    stock_parts: Default::default(),
                    added_part_huds: Default::default(),
                    chrome_paint: Default::default(),
                    sidebar_huds: Default::default(),
                    minimap_hud: Default::default(),
                    added_grid_scroll: Vec::new(),
                    tooltips: startup_tooltips,
                    tooltip_epoch: Instant::now(),

                    message_list: crate::ui::messages::MessageList::scenario(),
                    chat: Default::default(),
                    beacons: Default::default(),
                    in_game_menu: crate::ui::pause_menu::InGameMenuState::default(),
                    modal_latch: true,
                    pause_menu_has_saves: false,
                    dialog_ui: Default::default(),
                    connection_ui: Default::default(),
                    pause_menu_template: Default::default(),
                    internet_pause: Default::default(),
                    options_page: None,
                    options_page_category: None,
                    abort_secondary: Default::default(),
                    sound_dialog: None,
                    diplomacy_page: Default::default(),
                    restate_text: String::new(),
                    saved_game_browser: None,
                    in_game_options: startup_in_game_options,
                    combat_lights: Default::default(),
                    screen_shake: Default::default(),
                    line_trails: Default::default(),
                    lasers: Default::default(),
                    flying_credits: Default::default(),
                    talk_bubble: Default::default(),
                    electric_bolts: Default::default(),
                    radiation_beams: Default::default(),
                    tactical_composite: Default::default(),
                    unit_motion: Default::default(),
                    airstrike_shades: Default::default(),
                    placement_range_pulse: Default::default(),
                    superweapon_range_pulse: Default::default(),
                    detail: Default::default(),
                    ares_fps_counter: false,
                    pixel_fx: Default::default(),
                    hidden_super_anims: Default::default(),
                    super_timer_blinks: Default::default(),
                    super_timer_next_flip_ms: None,
                    super_timer_dock: Default::default(),
                    super_timer_frame: Default::default(),
                    super_timer_hud: crate::app::presentation::text_hud::TextHud::named("Timers"),
                    message_hud: crate::app::presentation::text_hud::TextHud::named("Messages"),
                    tooltip_hud: Default::default(),
                    layout_edit_hud: Default::default(),
                    outcome_banner_huds: Default::default(),
                    minimap: None,
                    radar_anim: None,
                    radar_movies: Default::default(),
                    commander_feedback: Default::default(),
                    chrono_screen: Default::default(),
                    scenario_pause: Default::default(),
                    radar_animation_source: None,
                    radar_content_insets: None,
                    has_radar: false,
                    loaded_radar_housing: None,
                    selection_overlay: None,
                    #[cfg(feature = "phobos")]
                    digital_display_enabled: phobos_client.digital_display_enabled,
                    #[cfg(feature = "phobos")]
                    show_placement_preview: phobos_client.show_placement_preview,
                    #[cfg(feature = "phobos")]
                    show_flash_on_selecting: phobos_client.show_flash_on_selecting,
                    #[cfg(feature = "phobos")]
                    center_pause_menu_background: false,
                    #[cfg(feature = "phobos")]
                    show_power_plant_enhancer_range: phobos_client
                        .show_power_plant_enhancer_range,
                    #[cfg(feature = "phobos")]
                    placement_preview_art: Default::default(),
                    #[cfg(feature = "phobos")]
                    sw_sidebar: crate::app::presentation::sw_sidebar::SwSidebarState {
                        required_significance: phobos_client
                            .superweapon_sidebar_required_significance,
                        ..Default::default()
                    },
                    #[cfg(feature = "phobos")]
                    sw_sidebar_art: None,
                    beacon_art: None,
                    shroud_buffer: None,
                    theater_name: "TEMPERATE".to_string(),
                    theater_ext: "tem".to_string(),
                    target_lines: startup_target_lines,
                    cached_cell_body_instances: Vec::new(),
                    cached_terrain_instances: Vec::new(),
                    terrain_grid: None,
                    overlays: Default::default(),
                    terrain_objects: Vec::new(),
                    overlay_names: BTreeMap::new(),
                    overlay_radar_colors: HashMap::new(),
                    house_color_map: HashMap::new(),
                    house_roster: HouseRoster::default(),
                    relation_colors: false,
                    team_colors: false,
                    team_by_owner: None,
                    superweapon_building_timers: false,
                    convenience_help: false,
                    relation_color_map: None,
                    relation_color_generation: 0,
                    lighting: Default::default(),
                    tile_atlas: None,
                    unit_atlas: None,
                    palette_set: None,
                    surface_palette: Default::default(),
                    sprite_atlas: None,
                    atlas_growth: Default::default(),
                    atlas_check: Default::default(),
                    atlas_refresh_owed: false,
                    overlay_atlas: None,
                    bridge_atlas: None,
                    sidebar_cameo_atlas: None,
                    sidebar_chrome: None,
                    outcome_banner_side_art: None,
                    ares_status_texts: None,
                    status_texts: Default::default(),
                    end_game_banner: None,
                    outcome_banner_presentation: Default::default(),
                    software_cursor: startup_software_cursor,
                },
                match_audio: Default::default(),
                match_diagnostics: Default::default(),
                #[cfg(feature = "telemetry-dashboard")]
                telemetry_timing: Default::default(),
                #[cfg(feature = "telemetry-dashboard")]
                telemetry_history: Default::default(),
                #[cfg(feature = "telemetry-dashboard")]
                report_history: Default::default(),
                #[cfg(feature = "telemetry-dashboard")]
                telemetry_tick_rate: Default::default(),
                map_basic: BasicSection::default(),
                map_ranking: crate::map::ranking::RankingSection::default(),
                loaded_map_source: None,
                loaded_map_hash: None,
                scenario_outcome: None,
                scenario_exit: None,
                scenario_restart_requested: false,
                scenario_elapsed_clock:
                    crate::app::match_runtime::frame_pacer::ScenarioElapsedClock::new(),
                configured_input_delay_ticks: input_delay_ticks,
                sandbox_full_visibility: false,
                debug_pause: false,
            },
            frontend: crate::app::frontend::state::FrontendState {
                headquarters: Default::default(),
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                jol_gui: None,
                shell_dialog_background: None,
                asset_import: Default::default(),
                #[cfg(windows)]
                game_data_setup,
                status_card: Default::default(),
                campaign_speed_control: startup_options.campaign_speed_control,
                external_launch: false,
                external_launch_error: None,
                external_rules_mismatch: None,
                match_result: None,
                match_result_at: None,
                external_progress: Default::default(),
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                graphics_lost: None,
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                browser_exit_pending: false,
                screen: GameScreen::default(),
                scenario_catalog,
                skirmish_modes,
                loading_session: None,
                frontend_main_rng: crate::sim::rng::MainRng::new(u64::from(frontend_seed.value)),
                startup_rng_seed: frontend_seed.value,
                legacy_crt_rng: crate::util::legacy_crt_rng::LegacyCrtRng::default(),
                next_match_correlation: 1,
                random_map_generation: None,
                random_map_retention: RandomMapGenerationRetention::default(),
                skirmish_preview_texture: None,
                preview_zoom: None,
                loading_progress:
                    crate::app::loading::pump::LoadingProgressState::standard_skirmish(),
                frontend_rules: startup_rules,
                shell_preview_overlay_registry: None,
                map_library: Default::default(),
                map_pictures: Default::default(),
                language_files: Default::default(),
                mods,
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                updater: Default::default(),
                skirmish_shell_state,
                choose_map_last_mode_row: None,
                multiplayer_shell_runtime,
                skirmish_shell_chrome,
                shell_controller: crate::ui::shell::controller::DialogController::default(),
                main_menu_shell_chrome: None,
                main_menu_movie: None,
                main_menu_movie_identity: None,
                main_menu_movie_clock: Default::default(),
                main_menu_shell_error,
                startup_files,
                status_screen_drawn: false,
                wide_menus: false,
                in_game_pictures: Default::default(),
                shell_first_paint_slide: None,
                shell_slide_active_shell: None,
                shell_monitor: Default::default(),
                shell_page_title: crate::ui::shell::static_reveal::PresentedKind1Static::new(
                    crate::ui::shell::static_reveal::HEADING_KIND1,
                ),
                shell_status_line: crate::ui::shell::static_reveal::PresentedKind1Static::new(
                    crate::ui::shell::static_reveal::STATUS_LINE_KIND1,
                ),
                panel_statics: Default::default(),
                shell_exit: None,
                quit_cascade: None,
                shell_message_box: None,
                options_dialog: None,
                options_reopen_at: None,
                keyboard_dialog: None,
                movie_list: None,
                movie_list_selection: -1,
                fullscreen_movie: None,
                credits_roll: None,
                campaign: None,
                campaign_art: None,
                load_saved_game: None,
                native_shell_ui: false,
                score_page: None,
                campaign_score_page: None,
                finished_game_count: 0,
                shell_route: Default::default(),
            },
            renderer: crate::app::renderer_state::RendererState {
                gpu,
                batch_renderer,
                headquarters_art,
                battle_hud_art,
                battle_hud_custom_art: None,
                performance_overlay,
                combat_light_renderer,
                screen_presentation:
                    crate::render::screen_presentation::ScreenPresentationPass::new(),
                terrain_draw_renderer,
                pass_log: Default::default(),
                instance_pool: crate::render::batch::InstanceBufferPool::new(),
                depth_view,
                shell_surface_presenter,
                upscale_pass: None,
                sidebar_surface: None,
                in_game_shell_surface: None,
                status_screen_fill,
                status_card_glow,
                bit_font,
                window_ui,
                outcome_banner_art,
                vxl_pose_frame_cache: std::cell::RefCell::new(Default::default()),
                model_frame: Default::default(),
                retail_screenshot_frame_cache: Default::default(),
                terrain_picture: Default::default(),
                native_z_seed: Default::default(),
                hd_voxels_seen: false,
                hd_art_zoom_pending: true,
            },
            process_assets,
            audio: startup_audio_runtime,
            persistence: crate::app::persistence::PersistenceState::new(options_profile),
            diag: crate::app::diagnostics::state::DiagnosticsState::new(
                match crate::sim::parity_digest::ParityDigestSink::from_env() {
                    Ok(sink) => {
                        if let Some(sink) = sink.as_ref() {
                            log::info!("parity digest capture -> {}", sink.path().display());
                        }
                        sink
                    }
                    Err(error) => {
                        log::error!("parity digest sink could not be opened: {error}");
                        None
                    }
                },
            ),
        };

                state.platform.cursor_confined = state.persistence.options_profile.lock_cursor;

                apply_startup_audio_profile(&state.persistence.options_profile, &mut state.audio);

                Self::sync_zoom_pass(
                    &state.platform,
                    &mut state.renderer,
                    &state.persistence.options_profile,
                );
                Self::sync_present_mode(
                    &state.platform,
                    &mut state.renderer.gpu,
                    &state.persistence.options_profile,
                );
                #[cfg(feature = "telemetry-dashboard")]
                attach_dashboard(&mut state.diag);

                if quickplay_allowed
                    && let Ok(quickplay) = std::env::var("RA2_QUICKPLAY")
                    && let Some(session) =
                        quickplay_launch_session(quickplay, &state.frontend.skirmish_modes)
                {
                    crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
                        &mut state.process_assets,
                        &session,
                    );
                    let mut clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
                    let seed = crate::app::match_bootstrap::read_match_seed(&mut clock);
                    let request =
                        crate::app::loading::pump::LoadingRequest::unverified_legacy_skirmish(
                            session, seed,
                        );
                    crate::app::loading::pump::begin_loading(&mut state, request);
                }

                crate::app::mods::finish_start(
                    &mut state.frontend,
                    &state.process_assets,
                    external_launch,
                );
                Ok(InitializationStep::Ready(Box::new(state), Vec::new()))
            })
        })
    }
}

pub(crate) fn quickplay_launch_session(
    selected_map: String,
    modes: &[crate::skirmish_modes::SkirmishGameMode],
) -> Option<crate::skirmish_launch::SkirmishLaunchSession> {
    use crate::skirmish_launch::{
        BATTLE_MODE_ID, LaunchCountry, LaunchStartPosition, LaunchTeam, SkirmishLaunchMode,
        SkirmishLaunchOptions, SkirmishLaunchSession, SkirmishLocalSlot,
    };
    let Some(battle) = crate::skirmish_modes::mode_by_id(modes, BATTLE_MODE_ID) else {
        log::warn!("RA2_QUICKPLAY needs the MPModesMD.ini Battle row; not launching");
        return None;
    };
    Some(SkirmishLaunchSession::from_rows(
        SkirmishLaunchMode::from_game_mode(battle),
        Some(selected_map),

        vec![crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: "Americans".to_string(),
            slot: SkirmishLocalSlot {
                country: LaunchCountry::America,
                country_random: false,

                color_index: 2,
                color_random: false,
                start_position: LaunchStartPosition::Position(0),
                team: LaunchTeam::None,
            },
            role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
        }],
        0,

        Vec::new(),
        SkirmishLaunchOptions {

            bases: false,
            unit_count: 0,
            ..SkirmishLaunchOptions::default()
        },
    ))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn startup_errors_are_described_in_the_language_in_use_not_the_hosts() {

        let io = std::io::Error::from_raw_os_error(3);
        let asset = crate::assets::error::AssetError::Io(io);
        let err = anyhow::Error::new(asset).context(crate::i18n::tr("JIM:CannotLoadArchives"));
        let text = describe_startup_error(&err);
        assert!(text.is_ascii(), "{text}");
        assert!(text.contains("Could not load the game archives"), "{text}");
        assert!(
            text.contains("does not exist") || text.contains("could not be read"),
            "{text}"
        );
        assert!(text.contains("os error 3"), "{text}");
    }

    #[test]
    fn asset_errors_keep_their_own_context() {
        let asset = crate::assets::error::AssetError::AssetNotFound {
            name: "SDBTNANM.SHP".to_owned(),
        };
        let err = anyhow::Error::new(asset).context("Required game-menu artwork is unavailable");
        let text = describe_startup_error(&err);
        assert!(text.contains("Missing game resource SDBTNANM.SHP"), "{text}");
        assert!(
            text.contains("Required game-menu artwork is unavailable"),
            "{text}"
        );
    }

    #[test]
    fn required_string_table_failure_is_retained_for_the_startup_error_screen() {
        let root = std::env::temp_dir().join(format!("jim-startup-csf-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for malformed in [false, true] {
            if malformed {
                std::fs::write(root.join("ra2md.csf"), b"bad").unwrap();
            }
            let assets = AssetManager::from_loose_root_for_test(&root);
            let mut error = None;
            let csf =
                startup_asset_or_error(crate::app::loading::init::load_csf(&assets), &mut error);
            assert!(csf.is_none());
            let first = error
                .clone()
                .expect("error screen must receive the failure");
            assert!(first.contains("ra2md.csf"), "{first}");
            assert!(
                first.contains(if malformed { "3 bytes" } else { "missing" }),
                "{first}"
            );

            startup_asset_or_error::<()>(Err(anyhow::anyhow!("later artwork failure")), &mut error);
            assert_eq!(error.as_deref(), Some(first.as_str()));
        }
        std::fs::remove_dir_all(root).unwrap();
    }


    #[test]
    #[ignore = "requires retail archives and JIM_SIDEBAR_FIXTURE_MAP"]
    fn quickplay_authored_capture_runs_300_production_frames_without_false_victory() {
        use crate::sim::house_state::HouseOutcomeKind;
        use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
        use crate::sim::world::{SimSoundEvent, TickLane};
        use crate::skirmish_launch::{
            AiDifficulty, LaunchCountry, LaunchStartPosition, LaunchTeam, PreFillHouseRoster,
            SkirmishAiSlot,
        };

        let path = std::env::var("JIM_SIDEBAR_FIXTURE_MAP").expect("exact neutral capture map");
        let root = crate::util::config::GameConfig::load()
            .unwrap()
            .paths
            .ra2_dir;
        let assets = crate::assets::asset_manager::AssetManager::new(
            &root,
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        for previous_empty_opponent in [false, true] {
            let mut session = quickplay_launch_session(path.clone(), &modes).unwrap();
            if previous_empty_opponent {

                session.opponents.push(SkirmishAiSlot {
                    raw_slot_index: 1,
                    country: LaunchCountry::Russia,
                    country_random: false,
                    color_index: 1,
                    color_random: false,
                    start_position: LaunchStartPosition::Position(1),
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Easy,
                });
                session.set_recorded_house_roster_for_test(
                    PreFillHouseRoster::from_compact_skirmish(1),
                );
            }
            let descriptor = MatchLaunchDescriptor::from_resolved(session).unwrap();
            let mut loaded =
                crate::headless_scenario::load_with_launch(&root, &path, 12345, descriptor)
                    .unwrap();
            assert_eq!(loaded.map.entities.len(), 19);
            assert_eq!(loaded.sim().entities().len(), 19, "no generated forces");
            let owner = loaded.sim().interner().get("Americans").unwrap();
            let authored: Vec<_> = loaded
                .sim()
                .entities()
                .values()
                .map(|e| e.stable_id())
                .collect();
            assert!(loaded.sim().entities().values().all(|e| e.owner() == owner));
            assert_eq!(
                loaded
                    .sim()
                    .houses()
                    .values()
                    .filter(|house| !house.multiplay_passive())
                    .count(),
                if previous_empty_opponent { 2 } else { 1 }
            );
            assert!(
                loaded.sim().path_grid().is_some(),
                "full construction publishes navigation"
            );
            assert!(loaded.sim().ready_outcome_for_owner(owner).is_none());

            let mut victory_edges = 0;
            let mut terminal_frame = None;
            for frame in 1..=300 {

                let output = loaded
                    .runtime
                    .advance_frame(
                        &[],
                        crate::app::types::SIM_TICK_MS,
                        TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .expect("fixture frame must complete");
                victory_edges += output.sound_events.iter().filter(|event| matches!(event,
                    SimSoundEvent::MatchOutcome { owner: event_owner, kind: HouseOutcomeKind::Victory }
                        if *event_owner == owner
                )).count();
                if previous_empty_opponent {
                    if loaded.sim().ready_outcome_for_owner(owner).is_some() {
                        assert!(!output.tick.frame_committed);
                        assert!(output.tick.terminal_score_finalized);
                        terminal_frame = Some(frame);
                        break;
                    }
                } else {
                    assert!(
                        output.tick.frame_committed,
                        "sandbox stopped on frame {frame}"
                    );
                    assert!(!output.tick.terminal_score_finalized);
                    assert!(loaded.sim().ready_outcome_for_owner(owner).is_none());
                    let house = &loaded.sim().houses()[&owner];
                    assert!(!house.has_won() && !house.has_lost() && !house.is_defeated());
                    assert!(
                        house.outcome().is_none(),
                        "no hidden false outcome on frame {frame}"
                    );
                }
            }
            assert_eq!(loaded.sim().entities().len(), 19);
            assert!(
                authored
                    .iter()
                    .all(|id| loaded.sim().entities().get(*id).is_some())
            );
            if previous_empty_opponent {
                let frame =
                    terminal_frame.expect("two-contender control must reach the ending loop");
                assert!(
                    frame <= 100,
                    "control must reproduce the observed early result"
                );
                assert_eq!(
                    victory_edges, 1,
                    "ordinary victory EVA remains a single edge"
                );
                eprintln!(
                    "Previous empty-opponent control: victory on production frame {frame}; 19 authored entities retained"
                );
            } else {
                assert_eq!(loaded.sim().session().tick(), 300);
                assert_eq!(victory_edges, 0, "no phantom victory EVA");
                let exit = crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::ExitMatch,
                );
                let output = loaded
                    .runtime
                    .advance_frame(
                        &[exit],
                        crate::app::types::SIM_TICK_MS,
                        TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .expect("fixture frame must complete");
                assert_eq!(output.tick.executed_commands, 1);
                assert!(!output.tick.frame_committed);
                assert!(
                    loaded.sim().quit_requested(),
                    "the sandbox still accepts explicit exit"
                );
                assert!(loaded.sim().ready_outcome_for_owner(owner).is_none());
                eprintln!(
                    "Authored quickplay: 300 production frames; 19 entities retained; no generated MCVs, victory state, EVA or ready exit; explicit ExitMatch still exits"
                );
            }
        }
    }

    #[derive(Debug, PartialEq)]
    enum StartupAudioCall {
        Sound(f64),
        Voice(f64),
        Score(f32),
        RepeatShuffle(bool, bool),
    }

    #[derive(Default)]
    struct RecordingStartupAudioOperations {
        calls: Vec<StartupAudioCall>,
    }

    impl StartupAudioProfileOperations for RecordingStartupAudioOperations {
        fn set_sound_volume(&mut self, volume: f64) {
            self.calls.push(StartupAudioCall::Sound(volume));
        }

        fn set_voice_volume(&mut self, volume: f64) {
            self.calls.push(StartupAudioCall::Voice(volume));
        }

        fn set_score_volume(&mut self, volume: f32) {
            self.calls.push(StartupAudioCall::Score(volume));
        }

        fn set_score_repeat_shuffle(&mut self, repeat: bool, shuffle: bool) {
            self.calls
                .push(StartupAudioCall::RepeatShuffle(repeat, shuffle));
        }
    }

    #[test]
    fn startup_audio_profile_applies_exact_values_in_native_order() {
        let profile = RetailOptionsProfile {
            sound_volume: 0.125,
            voice_volume: 0.5,
            score_volume: 0.875,
            is_score_repeat: true,
            is_score_shuffle: false,
            ..Default::default()
        };
        let mut operations = RecordingStartupAudioOperations::default();

        apply_startup_audio_profile(&profile, &mut operations);

        assert_eq!(
            operations.calls,
            vec![
                StartupAudioCall::Sound(0.125),
                StartupAudioCall::Voice(0.5),
                StartupAudioCall::Score(0.875),
                StartupAudioCall::RepeatShuffle(true, false),
            ]
        );
    }

    #[test]
    fn capture_dimensions_override_profile_and_remain_hidden() {
        let capture_dimensions = Some((1024, 768));
        let startup_options = RetailStartupOptions {
            audio_enabled: false,
            screen_width: 320,
            screen_height: 200,
            ..RetailStartupOptions::default()
        };
        let conflicting_ra2md_load = RetailOptionsLoad {
            retained_profile: crate::app::persistence::options_profile::RetailOptionsProfile {
                detail_level: 0,
                unit_action_lines: false,
                tooltips: false,
                screen_width: 640,
                screen_height: 480,
                sound_volume: 0.1,
                voice_volume: 0.2,
                score_volume: 0.3,
                ..Default::default()
            },
            startup_shell_screen: ScreenSize {
                width: 640,
                height: 480,
            },
        };
        let profile_loader_called = std::cell::Cell::new(false);
        let options_load = select_startup_options_load(
            capture_dimensions,
            &startup_options,
            Some(Path::new("C:/operator-profile")),
            |_, _| {
                profile_loader_called.set(true);
                conflicting_ra2md_load
            },
        );

        assert!(!profile_loader_called.get());
        assert_eq!(
            options_load,
            RetailOptionsLoad::without_settings(&RetailStartupOptions::default())
        );
        assert_eq!(
            startup_window_projection(options_load.startup_shell_screen, capture_dimensions),
            (1024, 768, false)
        );
        assert_eq!(
            options_load.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );

        let profile = &options_load.retained_profile;
        assert_eq!((profile.screen_width, profile.screen_height), (800, 600));
        assert_eq!(profile.detail_level, 2);
        assert!(profile.unit_action_lines);
        assert!(profile.tooltips);
        assert_eq!(
            (
                profile.sound_volume,
                profile.voice_volume,
                profile.score_volume,
            ),
            (0.7, 0.7, 0.4)
        );

        let options_projection =
            crate::app::persistence::options::in_game_options_from_profile(profile);
        assert_eq!(options_projection.detail_level, 2);
        assert!(options_projection.unit_action_lines);
        assert!(options_projection.tooltips);
    }
}

#[cfg(feature = "telemetry-dashboard")]
fn attach_dashboard(diag: &mut crate::app::diagnostics::state::DiagnosticsState) {
    diag.telemetry_server = match crate::app::telemetry_server::start_from_env() {
        Some(Ok(server)) => {
            crate::util::logging::enable_telemetry_capture();
            #[cfg(feature = "debug-tools")]
            let description = "Telemetry dashboard (offline debug tools enabled)";
            #[cfg(not(feature = "debug-tools"))]
            let description = "Read-only telemetry dashboard";
            eprintln!("{description}: {}", server.bootstrap_url());
            Some(server)
        }
        Some(Err(error)) => {
            log::error!("Telemetry dashboard could not start: {error}");
            None
        }
        None => None,
    };
}
