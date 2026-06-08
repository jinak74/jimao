use crate::app::persistence::options::audio::{self, AudioVolume};
use crate::app::persistence::options::launcher::dispatch_launcher_preview_event;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::{AppState, PlatformState};
use crate::i18n::{tr, tr_fill};
use crate::ui::main_menu_dialogs::options::{
    DisplayTarget, HAS_WINDOW_MODE_CONTROLS, LauncherCheckboxId, LauncherOptionsEvent,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Category {
    #[default]
    Display,
    Audio,
    Controls,
    Language,
    Assets,
}

impl Category {
    pub(crate) const ALL: [Self; 5] = [
        Self::Display,
        Self::Audio,
        Self::Controls,
        Self::Language,
        Self::Assets,
    ];

    pub(crate) fn label(self) -> String {
        tr(match self {
            Self::Display => "JIM:Display",
            Self::Audio => "JIM:HeadquartersSettingsAudio",
            Self::Controls => "JIM:Controls",
            Self::Language => "JIM:Language",
            Self::Assets => "JIM:HeadquartersSettingsAssets",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Language {
    Korean,
    English,
}

impl Language {
    fn choices() -> [Self; 2] {
        [Self::Korean, Self::English]
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Korean => "ko",
            Self::English => "en",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Korean => "조선어",
            Self::English => "English",
        }
    }

    fn is_available(self) -> bool {
        crate::i18n::choices()
            .iter()
            .any(|language| language.tag.eq_ignore_ascii_case(self.tag()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Down,
    Up,
}

impl Step {
    fn controls(action: impl Fn(Self) -> Action, down: bool, up: bool) -> Vec<SettingControl> {
        vec![
            SettingControl::new("−", action(Self::Down), down),
            SettingControl::new("+", action(Self::Up), up),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toggle {
    FullScreen,
    VSync,
    RightClickOrders,
    MouseWheelZoom,
    LockCursor,
}

impl Toggle {
    fn key(self) -> &'static str {
        match self {
            Self::FullScreen => "JIM:FullScreen",
            Self::VSync => "JIM:VSync",
            Self::RightClickOrders => "JIM:RightClickOrders",
            Self::MouseWheelZoom => "JIM:MouseWheelZoom",
            Self::LockCursor => "JIM:LockCursor",
        }
    }

    fn enabled(self, platform: &PlatformState, profile: &RetailOptionsProfile) -> bool {
        match self {
            Self::FullScreen => platform.window.fullscreen().is_some(),
            Self::VSync => profile.vsync,
            Self::RightClickOrders => profile.right_click_orders,
            Self::MouseWheelZoom => profile.mouse_wheel_zoom,
            Self::LockCursor => profile.lock_cursor,
        }
    }

    fn store(self, profile: &mut RetailOptionsProfile, enabled: bool) -> LauncherCheckboxId {
        match self {
            Self::FullScreen => {
                profile.full_screen = enabled;
                LauncherCheckboxId::FullScreen
            }
            Self::VSync => {
                profile.vsync = enabled;
                LauncherCheckboxId::VSync
            }
            Self::RightClickOrders => {
                profile.right_click_orders = enabled;
                LauncherCheckboxId::RightClickOrders
            }
            Self::MouseWheelZoom => {
                profile.mouse_wheel_zoom = enabled;
                LauncherCheckboxId::MouseWheelZoom
            }
            Self::LockCursor => {
                profile.lock_cursor = enabled;
                LauncherCheckboxId::LockCursor
            }
        }
    }

    fn row(self, platform: &PlatformState, profile: &RetailOptionsProfile) -> SettingRow {
        let on = self.enabled(platform, profile);
        let mut control = SettingControl::new(
            tr(if on {
                "JIM:HeadquartersSettingsOn"
            } else {
                "JIM:HeadquartersSettingsOff"
            }),
            Action::Toggle(self),
            self != Self::FullScreen || platform.capture_client_size.is_none(),
        );
        control.selected = on;
        SettingRow {
            label: tr(self.key()),
            value: None,
            controls: vec![control],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Toggle(Toggle),
    RestoreWindow,
    ChangeDisplay(Step),
    ChangeVolume(AudioVolume, Step),
    SetLanguage(Language),
    OpenAssets,
    OpenAdvanced,
    OpenHotkeys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Continue,
    OpenAssets,
    OpenAdvanced,
    OpenHotkeys,
}

pub(crate) struct SettingRow {
    pub(crate) label: String,
    pub(crate) value: Option<String>,
    pub(crate) controls: Vec<SettingControl>,
}

pub(crate) struct SettingControl {
    pub(crate) label: String,
    pub(crate) action: Action,
    pub(crate) enabled: bool,
    pub(crate) selected: bool,
}

impl SettingControl {
    fn new(label: impl Into<String>, action: Action, enabled: bool) -> Self {
        Self {
            label: label.into(),
            action,
            enabled,
            selected: false,
        }
    }
}

fn open_row(key: &str, button_key: &str, action: Action, enabled: bool) -> SettingRow {
    SettingRow {
        label: tr(key),
        value: None,
        controls: vec![SettingControl::new(tr(button_key), action, enabled)],
    }
}

fn monitor_choices(platform: &PlatformState) -> Vec<(DisplayTarget, String)> {
    std::iter::once((DisplayTarget::Auto, tr("JIM:DisplayAuto")))
        .chain(
            crate::app::display_target::current_displays(&platform.window)
                .into_iter()
                .enumerate()
                .map(|(index, monitor)| {
                    let choice = monitor.choice();
                    (
                        DisplayTarget::Fixed(choice.id.clone()),
                        choice.label(index + 1),
                    )
                }),
        )
        .collect()
}

fn display_index(choices: &[(DisplayTarget, String)], selected: &DisplayTarget) -> usize {
    choices
        .iter()
        .position(|(target, _)| target == selected)
        .unwrap_or(0)
}

fn volume(profile: &RetailOptionsProfile, channel: AudioVolume) -> u32 {
    let value = match channel {
        AudioVolume::Score => profile.score_volume,
        AudioVolume::Sound => profile.sound_volume,
        AudioVolume::Voice => profile.voice_volume,
    };
    (value.clamp(0.0, 1.0) * 100.0).round() as u32
}

fn volume_row(profile: &RetailOptionsProfile, channel: AudioVolume, key: &str) -> SettingRow {
    let value = volume(profile, channel);
    SettingRow {
        label: tr(key),
        value: Some(format!("{value}%")),
        controls: Step::controls(
            |step| Action::ChangeVolume(channel, step),
            value > 0,
            value < 100,
        ),
    }
}

fn advanced_row(retail_ready: bool) -> SettingRow {
    open_row(
        "JIM:HeadquartersSettingsAdvanced",
        "JIM:HeadquartersSettingsOpen",
        Action::OpenAdvanced,
        retail_ready,
    )
}

pub(crate) fn rows(
    category: Category,
    platform: &PlatformState,
    profile: &RetailOptionsProfile,
    retail_ready: bool,
) -> Vec<SettingRow> {
    match category {
        Category::Display => {
            let mut rows = Vec::new();
            if HAS_WINDOW_MODE_CONTROLS {
                let monitors = monitor_choices(platform);
                let selected = display_index(&monitors, &profile.display);
                let can_change_display =
                    monitors.len() > 1 && platform.capture_client_size.is_none();
                rows.push(Toggle::FullScreen.row(platform, profile));
                rows.push(SettingRow {
                    label: tr("JIM:HeadquartersSettingsMonitor"),
                    value: Some(monitors[selected].1.clone()),
                    controls: Step::controls(
                        Action::ChangeDisplay,
                        can_change_display,
                        can_change_display,
                    ),
                });
            }
            rows.push(Toggle::VSync.row(platform, profile));
            if HAS_WINDOW_MODE_CONTROLS {
                rows.push(open_row(
                    "JIM:SetWindowSize",
                    "JIM:HeadquartersSettingsRestore",
                    Action::RestoreWindow,
                    platform.capture_client_size.is_none(),
                ));
            }
            rows.push(advanced_row(retail_ready));
            rows
        }
        Category::Audio => vec![
            volume_row(profile, AudioVolume::Score, "JIM:HeadquartersSettingsMusic"),
            volume_row(
                profile,
                AudioVolume::Sound,
                "JIM:HeadquartersSettingsEffects",
            ),
            volume_row(profile, AudioVolume::Voice, "JIM:HeadquartersSettingsVoice"),
            advanced_row(retail_ready),
        ],
        Category::Controls => vec![
            Toggle::RightClickOrders.row(platform, profile),
            Toggle::MouseWheelZoom.row(platform, profile),
            Toggle::LockCursor.row(platform, profile),
            open_row(
                "JIM:HeadquartersSettingsKeyboard",
                "JIM:HeadquartersSettingsOpen",
                Action::OpenHotkeys,
                retail_ready,
            ),
        ],
        Category::Language => {
            let selected = crate::i18n::selected_language();
            vec![SettingRow {
                label: tr("JIM:Language"),
                value: None,
                controls: Language::choices()
                    .into_iter()
                    .map(|language| SettingControl {
                        label: language.label().into(),
                        action: Action::SetLanguage(language),
                        enabled: language.is_available(),
                        selected: selected.eq_ignore_ascii_case(language.tag()),
                    })
                    .collect(),
            }]
        }
        Category::Assets => {
            let value = platform
                .game_config
                .as_ref()
                .map(|config| config.paths.ra2_dir.display().to_string())
                .unwrap_or_else(|| tr("JIM:NoGameInstallation"));
            let action = if cfg!(windows) {
                Some("JIM:HeadquartersSettingsManage")
            } else if crate::ui::asset_import::AVAILABLE {
                Some("JIM:HeadquartersSettingsChangeFolder")
            } else {
                None
            };
            vec![SettingRow {
                label: tr("JIM:HeadquartersSettingsAssetFolder"),
                value: Some(value),
                controls: action
                    .map(|label| SettingControl::new(tr(label), Action::OpenAssets, true))
                    .into_iter()
                    .collect(),
            }]
        }
    }
}

enum Change {
    Launcher(LauncherOptionsEvent),
    Volume(AudioVolume, f32),
}

fn settings_error(reason: &dyn std::fmt::Display) -> String {
    tr_fill("JIM:HeadquartersSettingsSaveError", &[("reason", reason)])
}

pub(crate) fn apply(state: &mut AppState, action: Action) -> Result<Outcome, String> {
    use LauncherOptionsEvent as E;

    let window_controls_locked =
        !HAS_WINDOW_MODE_CONTROLS || state.platform.capture_client_size.is_some();
    let mut next = state.persistence.options_profile.clone();
    let change = match action {
        Action::OpenAssets => return Ok(Outcome::OpenAssets),
        Action::OpenAdvanced => return Ok(Outcome::OpenAdvanced),
        Action::OpenHotkeys => return Ok(Outcome::OpenHotkeys),
        Action::Toggle(toggle) => {
            if toggle == Toggle::FullScreen && window_controls_locked {
                return Ok(Outcome::Continue);
            }
            let enabled = !toggle.enabled(&state.platform, &next);
            Change::Launcher(E::Toggled(toggle.store(&mut next, enabled), enabled))
        }
        Action::RestoreWindow => {
            if window_controls_locked {
                return Ok(Outcome::Continue);
            }
            next.full_screen = false;
            Change::Launcher(E::SetWindowSizeRequested)
        }
        Action::ChangeDisplay(step) => {
            if window_controls_locked {
                return Ok(Outcome::Continue);
            }
            let choices = monitor_choices(&state.platform);
            let count = choices.len();
            if count == 1 {
                return Ok(Outcome::Continue);
            }
            let index = display_index(&choices, &next.display);
            let index = match step {
                Step::Down => (index + count - 1) % count,
                Step::Up => (index + 1) % count,
            };
            next.display = choices[index].0.clone();
            Change::Launcher(E::DisplaySelected(next.display.clone()))
        }
        Action::ChangeVolume(channel, step) => {
            let old = volume(&next, channel);
            let percent = match step {
                Step::Down => old.saturating_sub(10),
                Step::Up => (old + 10).min(100),
            };
            if percent == old {
                return Ok(Outcome::Continue);
            }
            let amount = percent as f32 / 100.0;
            match channel {
                AudioVolume::Score => next.set_score_volume(f64::from(amount)),
                AudioVolume::Sound => next.sound_volume = amount,
                AudioVolume::Voice => next.voice_volume = amount,
            }
            Change::Volume(channel, amount)
        }
        Action::SetLanguage(language) => {
            if !language.is_available() {
                return Err(tr("JIM:HeadquartersSettingsLanguageUnavailable"));
            }
            let tag = language.tag().to_owned();
            next.language = Some(tag.clone());
            Change::Launcher(E::LanguageSelected(tag))
        }
    };

    let config = state
        .platform
        .game_config
        .as_ref()
        .ok_or_else(|| tr("JIM:HeadquartersSettingsProfileUnavailable"))?;
    // 파일에 새 값을 쓴 뒤에만 화면과 오디오에 반영한다.
    next.commit_settings(config.paths.settings_dir())
        .map_err(|error| settings_error(&error))?;

    match change {
        Change::Launcher(event) => dispatch_launcher_preview_event(
            &mut state.platform,
            &mut state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &mut state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            event,
        ),
        Change::Volume(channel, amount) => {
            audio::set_volume(
                &mut state.audio,
                &mut state.persistence.options_profile,
                channel,
                amount,
            );
            if channel == AudioVolume::Score && amount == 0.0 {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state.audio.queue_then_stop_score_zero(now);
            }
        }
    }
    state.platform.window.request_redraw();
    Ok(Outcome::Continue)
}
