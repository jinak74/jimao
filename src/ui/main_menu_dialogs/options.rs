pub(crate) mod shell;

use crate::ui::shell::page::PageCue;
use std::ops::{Index, IndexMut};

pub(crate) const LAUNCHER_LABEL_SPECS: &[(&str, &str)] = &[
    ("GUI:OptionsMenu", "Options"),
    ("GUI:MainMenu", "Main Menu"),
    ("GUI:Keyboard", "Keyboard"),
    ("GUI:DisplayOptions", "Display Options"),
    ("GUI:GameOptions", "Game Options"),
    ("GUI:UIOptions", "UI Options"),
    ("GUI:AudioOptions", "Audio Options"),
    ("GUI:VisualDetails", "Visual Details"),
    ("GUI:Difficulty", "Difficulty"),
    ("GUI:Tooltips", "Tooltips"),
    ("GUI:ScrollRate", "Scroll Rate"),
    ("GUI:TargetLines", "Target Lines"),
    ("GUI:ShowHidden", "See Hidden Objects"),
    ("GUI:MusicVolume", "Music Volume"),
    ("GUI:SoundVolume", "Sound Volume"),
    ("GUI:VoiceVolume", "Voice Volume"),
    ("GUI:Blank", ""),
    ("TXT_LOW", "Low"),
    ("TXT_HIGH", "High"),
    ("TXT_EASY", "Easy"),
    ("TXT_NORMAL", "Normal"),
    ("TXT_HARD", "Hard"),
    ("TXT_SLOWEST", "Slowest"),
    ("TXT_SLOWER", "Slower"),
    ("TXT_SLOW", "Slow"),
    ("TXT_MEDIUM", "Medium"),
    ("TXT_FAST", "Fast"),
    ("TXT_FASTER", "Faster"),
    ("TXT_FASTEST", "Fastest"),
    ("GUI:Back", "Back"),
    ("GUI:GameControls", "Game Controls"),
    ("GUI:Yes", "Yes"),
    ("GUI:No", "No"),
];

const BROWSER: bool = cfg!(all(target_arch = "wasm32", target_os = "unknown"));

pub(crate) const HAS_VSYNC: bool = !BROWSER;

pub(crate) const HAS_HD_MAP_PREVIEWS: bool = !BROWSER;

pub(crate) const HAS_CHECK_FOR_UPDATES: bool = !BROWSER;

pub(crate) const HAS_MODS: bool = !BROWSER;

pub(crate) const HAS_WINDOW_MODE_CONTROLS: bool = !cfg!(target_os = "android");

pub(crate) const HAS_SET_WINDOW_SIZE: bool = !BROWSER && HAS_WINDOW_MODE_CONTROLS;

pub(crate) fn ares_choices() -> Vec<crate::util::ares_launch::AresSetting> {
    use crate::util::ares_launch::AresSetting;
    vec![AresSetting::Auto, AresSetting::On, AresSetting::Off]
}

pub(crate) fn ares_label(setting: crate::util::ares_launch::AresSetting) -> String {
    use crate::util::ares_launch::AresSetting;
    crate::i18n::tr(match setting {
        AresSetting::Auto => "JIM:AresSettingAuto",
        AresSetting::On => "JIM:AresSettingOn",
        AresSetting::Off => "JIM:AresSettingOff",
    })
}

pub(crate) fn kratos_choices() -> Vec<crate::util::kratos_launch::KratosSetting> {
    use crate::util::kratos_launch::KratosSetting;
    vec![KratosSetting::Auto, KratosSetting::On, KratosSetting::Off]
}

pub(crate) fn kratos_label(setting: crate::util::kratos_launch::KratosSetting) -> String {
    use crate::util::kratos_launch::KratosSetting;
    crate::i18n::tr(match setting {
        KratosSetting::Auto => "JIM:KratosSettingAuto",
        KratosSetting::On => "JIM:KratosSettingOn",
        KratosSetting::Off => "JIM:KratosSettingOff",
    })
}

pub(crate) fn npatch_choices() -> Vec<crate::util::npatch_launch::NpatchSetting> {
    use crate::util::npatch_launch::NpatchSetting;
    vec![NpatchSetting::Auto, NpatchSetting::On, NpatchSetting::Off]
}

pub(crate) fn npatch_label(setting: crate::util::npatch_launch::NpatchSetting) -> String {
    use crate::util::npatch_launch::NpatchSetting;
    crate::i18n::tr(match setting {
        NpatchSetting::Auto => "JIM:NPatchSettingAuto",
        NpatchSetting::On => "JIM:NPatchSettingOn",
        NpatchSetting::Off => "JIM:NPatchSettingOff",
    })
}

pub(crate) fn zoom_label(zoom: Zoom, (width, height): (u32, u32), original_shape: bool) -> String {
    let shape = if original_shape {
        FrameShape::Original
    } else {
        FrameShape::Window
    };
    let geometry = ZoomGeometry::new(width, height, zoom.percent(width, height), shape);
    let (width, height) = (&geometry.src_width, &geometry.src_height);
    match zoom {
        Zoom::Auto => {
            crate::i18n::tr_fill("JIM:ZoomAuto", &[("width", width), ("height", height)])
        }
        Zoom::Percent(percent) => crate::i18n::tr_fill(
            "JIM:ZoomPercent",
            &[("percent", &percent), ("width", width), ("height", height)],
        ),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GraphicsApi {
    #[default]
    Auto,
    Vulkan,
    DirectX12,
    OpenGl,
}

impl GraphicsApi {

    const ALL: [Self; 4] = [Self::Auto, Self::DirectX12, Self::Vulkan, Self::OpenGl];

    pub(crate) fn from_ini_value(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "vulkan" | "vk" => Self::Vulkan,
            "dx12" | "directx12" | "directx 12" | "d3d12" => Self::DirectX12,
            "opengl" => Self::OpenGl,
            _ => Self::Auto,
        }
    }

    pub(crate) fn ini_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::DirectX12 => "dx12",
            Self::OpenGl => "opengl",
        }
    }

    pub(crate) fn backend(self) -> Option<wgpu::Backend> {
        match self {
            Self::Auto => None,
            Self::Vulkan => Some(wgpu::Backend::Vulkan),
            Self::DirectX12 => Some(wgpu::Backend::Dx12),
            Self::OpenGl => Some(wgpu::Backend::Gl),
        }
    }

    pub(crate) fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    pub(crate) fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::Auto => "JIM:GraphicsApiAuto",
            Self::DirectX12 => "JIM:GraphicsApiDirectX12",
            Self::Vulkan => "JIM:GraphicsApiVulkan",
            Self::OpenGl => "JIM:GraphicsApiOpenGl",
        })
    }
}

pub(crate) const HAS_GRAPHICS_API: bool = cfg!(target_os = "windows");

pub(crate) const HAS_AUDIO_OUTPUT: bool = !cfg!(all(
    feature = "wasm",
    target_arch = "wasm32",
    target_os = "unknown"
));

const AUDIO_OUTPUTS_REFRESH_MS: u64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioOutputChoice {

    pub(crate) id: String,

    pub(crate) name: String,

    pub(crate) short: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LauncherButton {

    Exit(LauncherParentResult),

    Category(Category),

    InGameOptions,

    InGameBack,

    CheckForUpdates,

    EditLayout,

    SetWindowSize,

    InGameKeyboard,

    InGameSound,
}

impl LauncherButton {

    pub(crate) const fn on_page(self) -> bool {
        matches!(
            self,
            Self::CheckForUpdates
                | Self::EditLayout
                | Self::SetWindowSize
                | Self::InGameKeyboard
                | Self::InGameSound
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Zoom {

    #[default]
    Auto,

    Percent(u32),
}

impl Zoom {

    pub(crate) const STEP: u32 = 50;

    pub(crate) fn choices(width: u32, height: u32) -> Vec<Self> {
        std::iter::once(Self::Auto)
            .chain(
                (100..=Self::largest_percent(width, height))
                    .step_by(Self::STEP as usize)
                    .map(Self::Percent),
            )
            .collect()
    }

    fn largest_percent(width: u32, height: u32) -> u32 {
        let fits = (width * 100 / 640).min(height * 100 / 480);
        (fits / Self::STEP * Self::STEP).max(100)
    }

    pub(crate) fn percent(self, width: u32, height: u32) -> u32 {
        match self {
            Self::Auto => (width / 800).min(height / 600).max(1) * 100,
            Self::Percent(percent) => percent.clamp(100, Self::largest_percent(width, height)),
        }
    }

    pub(crate) const fn ini_value(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Percent(percent) => percent as i32,
        }
    }

    pub(crate) fn from_ini_value(value: i32) -> Self {
        match u32::try_from(value) {
            Ok(factor @ 1..=3) => Self::Percent(factor * 100),
            Ok(percent @ 100..=10_000) if percent % Self::STEP == 0 => Self::Percent(percent),
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameShape {

    #[default]
    Window,

    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoomGeometry {

    pub percent: u32,
    pub src_width: u32,
    pub src_height: u32,

    pub origin: (u32, u32),
}

impl ZoomGeometry {
    pub fn new(window_width: u32, window_height: u32, percent: u32, shape: FrameShape) -> Self {
        let percent = percent.max(100);
        let mut src_width = (window_width * 100 / percent).max(1);
        let mut src_height = (window_height * 100 / percent).max(1);
        if shape == FrameShape::Original {
            if src_width * 3 > src_height * 4 {
                src_width = (src_height * 4 / 3).max(1);
            } else {
                src_height = (src_width * 3 / 4).max(1);
            }
        }
        let zoom = Self {
            percent,
            src_width,
            src_height,
            origin: (0, 0),
        };
        let (frame_width, frame_height) = zoom.frame_size();
        Self {
            origin: (
                window_width.saturating_sub(frame_width) / 2,
                window_height.saturating_sub(frame_height) / 2,
            ),
            ..zoom
        }
    }

    pub fn scale(self) -> f32 {
        self.percent as f32 / 100.0
    }

    pub fn is_sharp(self) -> bool {
        self.percent.is_multiple_of(100)
    }

    pub fn frame_size(self) -> (u32, u32) {
        (
            self.src_width * self.percent / 100,
            self.src_height * self.percent / 100,
        )
    }

    pub fn is_whole_window(self, window_width: u32, window_height: u32) -> bool {
        self.percent == 100 && (self.src_width, self.src_height) == (window_width, window_height)
    }

    pub fn window_to_source(self, x: f32, y: f32) -> (f32, f32) {
        let scale = self.scale();
        (
            ((x - self.origin.0 as f32) / scale).clamp(0.0, (self.src_width - 1) as f32),
            ((y - self.origin.1 as f32) / scale).clamp(0.0, (self.src_height - 1) as f32),
        )
    }

    pub fn source_to_window(self, x: f32, y: f32) -> (f32, f32) {
        let scale = self.scale();
        (
            x * scale + self.origin.0 as f32,
            y * scale + self.origin.1 as f32,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) enum SidebarSize {
    #[default]
    Normal,
    Large,
    ExtraLarge,
}

impl SidebarSize {

    const ALL: [Self; 3] = [Self::Normal, Self::Large, Self::ExtraLarge];

    pub(crate) fn label(self) -> String {
        crate::i18n::tr(
            [
                "JIM:SidebarNormal",
                "JIM:SidebarLarge",
                "JIM:SidebarExtraLarge",
            ][self as usize],
        )
    }

    const fn requested_percent(self) -> u32 {
        100 + 50 * self as u32
    }

    fn fits(self, frame_width: u32, frame_height: u32) -> bool {
        let percent = self.requested_percent();
        percent == 100
            || (frame_width * 100 >= 640 * percent && frame_height * 100 >= 480 * percent)
    }

    pub(crate) fn choices(frame_width: u32, frame_height: u32) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|size| size.fits(frame_width, frame_height))
            .collect()
    }

    pub(crate) fn in_effect(self, frame_width: u32, frame_height: u32) -> Self {
        Self::ALL
            .into_iter()
            .rev()
            .find(|size| *size <= self && size.fits(frame_width, frame_height))
            .unwrap_or(Self::Normal)
    }

    pub(crate) fn percent(self, frame_width: u32, frame_height: u32) -> u32 {
        self.in_effect(frame_width, frame_height)
            .requested_percent()
    }

    pub(crate) const fn ini_value(self) -> i32 {
        self.requested_percent() as i32
    }

    pub(crate) const fn from_ini_value(value: i32) -> Self {
        match value {
            150 => Self::Large,
            200 => Self::ExtraLarge,
            _ => Self::Normal,
        }
    }
}

fn saved_row<T: Copy>(all: &[T], index: i32) -> T {
    *usize::try_from(index)
        .ok()
        .and_then(|index| all.get(index))
        .unwrap_or(&all[0])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SidebarColumns {
    #[default]
    Two,
    Three,
    Four,
    Five,
}

impl SidebarColumns {

    const ALL: [Self; 4] = [Self::Two, Self::Three, Self::Four, Self::Five];

    pub(crate) fn label(self) -> String {
        crate::i18n::tr(
            [
                "JIM:SidebarColumnsTwo",
                "JIM:SidebarColumnsThree",
                "JIM:SidebarColumnsFour",
                "JIM:SidebarColumnsFive",
            ][self as usize],
        )
    }

    pub(crate) fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    pub(crate) const fn count(self) -> usize {
        self as usize + 2
    }

    pub(crate) const fn ini_value(self) -> i32 {
        self.count() as i32
    }

    pub(crate) fn from_ini_value(value: i32) -> Self {
        saved_row(&Self::ALL, value - 2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HealthBarMode {

    #[default]
    Vanilla,

    Always,

    AlwaysExceptFull,
}

impl HealthBarMode {

    const ALL: [Self; 3] = [Self::Vanilla, Self::Always, Self::AlwaysExceptFull];

    pub(crate) fn label(self) -> String {
        crate::i18n::tr(
            [
                "JIM:HealthBarsOriginal",
                "JIM:HealthBarsAll",
                "JIM:HealthBarsNotFull",
            ][self as usize],
        )
    }

    pub(crate) fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    pub(crate) const fn ini_value(self) -> i32 {
        self as i32
    }

    pub(crate) fn from_ini_value(value: i32) -> Self {
        saved_row(&Self::ALL, value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HdLook {
    #[default]
    Off,
    On,
}

impl HdLook {
    const ALL: [Self; 2] = [Self::Off, Self::On];

    pub(crate) fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    pub(crate) const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    pub(crate) const fn from_on(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }

    pub(crate) fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::Off => "JIM:HdLookOff",
            Self::On => "JIM:HdLookOn",
        })
    }

    pub(crate) fn choices_without_pack() -> Vec<Self> {
        vec![Self::Off]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ColorVisionMode {

    #[default]
    Off,

    Generic,

    Deuteranopia,

    Protanopia,

    Tritanopia,
}

impl ColorVisionMode {

    const ALL: [Self; 5] = [
        Self::Off,
        Self::Generic,
        Self::Deuteranopia,
        Self::Protanopia,
        Self::Tritanopia,
    ];

    pub(crate) fn label(self) -> String {
        crate::i18n::tr(
            [
                "JIM:ColorVisionOff",
                "JIM:ColorVisionGeneric",
                "JIM:ColorVisionDeuteranopia",
                "JIM:ColorVisionProtanopia",
                "JIM:ColorVisionTritanopia",
            ][self as usize],
        )
    }

    pub(crate) fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    pub(crate) const fn ini_value(self) -> i32 {
        self as i32
    }

    pub(crate) fn from_ini_value(value: i32) -> Self {
        saved_row(&Self::ALL, value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisplayChoice {

    pub(crate) id: String,
    pub(crate) width: u32,
    pub(crate) height: u32,

    pub(crate) refresh_millihertz: Option<u32>,
}

impl DisplayChoice {

    pub(crate) fn label(&self, number: usize) -> String {
        let (width, height) = (&self.width, &self.height);
        match self.refresh_millihertz {

            Some(millihertz) if millihertz > 0 => crate::i18n::tr_fill(
                "JIM:DisplayScreenRate",
                &[
                    ("number", &number),
                    ("width", width),
                    ("height", height),
                    ("rate", &(millihertz / 1000)),
                ],
            ),
            _ => crate::i18n::tr_fill(
                "JIM:DisplayScreen",
                &[("number", &number), ("width", width), ("height", height)],
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum DisplayTarget {

    #[default]
    Auto,

    Fixed(String),
}

impl DisplayTarget {

    pub(crate) fn ini_value(&self) -> &str {
        match self {
            Self::Auto => "",
            Self::Fixed(id) => id,
        }
    }

    pub(crate) fn from_ini_value(value: &str) -> Self {
        if value.is_empty() {
            Self::Auto
        } else {
            Self::Fixed(value.to_owned())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LauncherComboId {
    Zoom,
    Sidebar,
    SidebarColumns,
    Display,
    HealthBars,

    ColorVision,

    HdLook,

    Language,

    Ares,

    Kratos,

    Npatch,

    GraphicsApi,

    AudioOutput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LauncherOptionsLabels(Vec<(&'static str, String)>);

impl LauncherOptionsLabels {
    pub(crate) fn resolve(csf: &dyn Fn(&str) -> Option<String>) -> Self {
        Self(
            LAUNCHER_LABEL_SPECS
                .iter()
                .map(|&(key, fallback)| (key, csf(key).unwrap_or_else(|| fallback.to_owned())))
                .collect(),
        )
    }

    pub(crate) fn get(&self, key: &str) -> &str {
        self.0
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, text)| text)
    }

    pub(crate) fn set(&mut self, key: &str, text: String) {
        if let Some(entry) = self.0.iter_mut().find(|(k, _)| *k == key) {
            entry.1 = text;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LauncherTrackbarId {
    Detail,
    Difficulty,
    Scroll,
    Score,
    Sound,
    Voice,

    HouseColorStrength,

    SidebarColumns,

    GameSpeed,
}

impl LauncherTrackbarId {
    pub(crate) const COUNT: usize = Self::GameSpeed as usize + 1;

    const fn steps(self) -> &'static [&'static str] {
        match self {
            Self::Detail => &["TXT_LOW", "TXT_HIGH"],
            Self::Difficulty => &["TXT_EASY", "TXT_NORMAL", "TXT_HARD"],
            Self::Scroll => &[
                "TXT_SLOWEST",
                "TXT_SLOWER",
                "TXT_SLOW",
                "TXT_MEDIUM",
                "TXT_FAST",
                "TXT_FASTER",
                "TXT_FASTEST",
            ],
            _ => &[],
        }
    }

    const fn maximum(self) -> u8 {
        match self {
            Self::Score | Self::Sound | Self::Voice => 10,
            Self::GameSpeed => crate::ui::shell::game_speed::MAX_POSITION as u8,
            Self::SidebarColumns => (SidebarColumns::ALL.len() - 1) as u8,
            Self::HouseColorStrength => {
                crate::rules::house_colors::STRENGTH_MAX - crate::rules::house_colors::STRENGTH_MIN
            }
            _ => self.steps().len() as u8 - 1,
        }
    }

    const fn value_base(self) -> i32 {
        match self {
            Self::HouseColorStrength => crate::rules::house_colors::STRENGTH_MIN as i32,
            Self::SidebarColumns => 2,
            _ => 0,
        }
    }

    pub(crate) const fn plaque_reserve(self) -> i32 {
        match self {
            Self::Score | Self::Sound | Self::Voice | Self::SidebarColumns => 50,
            _ => 0,
        }
    }

    const fn is_audio(self) -> bool {
        matches!(self, Self::Score | Self::Sound | Self::Voice)
    }

    pub(crate) const fn fixed_in_match(self) -> bool {
        matches!(self, Self::Difficulty | Self::HouseColorStrength)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LauncherCheckboxId {
    Tooltips,
    TargetLines,
    ShowHidden,

    FullScreen,

    OriginalShape,

    YrOriginalStyle,

    ShiftQueue,

    AutoRepair,

    #[cfg(target_os = "android")]
    Ra2Mode,

    MouseWheelZoom,

    #[cfg(target_os = "android")]
    TouchControls,

    RightClickOrders,

    MinimapBeacons,

    LockCursor,

    HdRadar,

    SmoothSidebar,

    SmoothOnlineMenus,

    WideMainMenu,
    VSync,

    RenderInterpolation,

    HighRefreshRateInBattle,

    HdMapPreviews,

    PerformanceStats,

    ShowStringKeys,

    CustomEndGameBanner,
    CustomEndGameScore,
    CustomEndGameMovie,

    CommanderFeedback,
    DetailedEvaText,

    ConvenienceHelp,

    BuildingProductionQueue,

    CompactSuperTimers,

    GroupedSuperTimers,
}

impl LauncherCheckboxId {
    pub(crate) const COUNT: usize = Self::GroupedSuperTimers as usize + 1;

    const fn publishes(self) -> bool {
        !matches!(self, Self::Tooltips | Self::TargetLines | Self::ShowHidden)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setting {
    List(LauncherComboId),
    Slider(LauncherTrackbarId),
    Checkbox(LauncherCheckboxId),
}

impl Setting {

    pub(crate) fn text(self) -> (&'static str, &'static str) {
        if self == Self::Slider(LauncherTrackbarId::SidebarColumns) {
            return ("JIM:SidebarColumns", "JIM:SidebarColumnsHelp");
        }
        ROWS.iter()
            .find(|row| row.setting == self)
            .map_or(("", ""), |row| (row.caption, row.help))
    }

    const fn available(self) -> bool {
        match self {
            Self::Checkbox(LauncherCheckboxId::FullScreen)
            | Self::List(LauncherComboId::Display) => HAS_WINDOW_MODE_CONTROLS,
            Self::Checkbox(
                LauncherCheckboxId::VSync | LauncherCheckboxId::HighRefreshRateInBattle,
            ) => HAS_VSYNC,
            Self::List(LauncherComboId::GraphicsApi) => HAS_GRAPHICS_API,
            Self::List(LauncherComboId::AudioOutput) => HAS_AUDIO_OUTPUT,
            Self::Checkbox(LauncherCheckboxId::HdMapPreviews) => HAS_HD_MAP_PREVIEWS,
            _ => true,
        }
    }
}

pub(crate) struct Row {
    pub(crate) setting: Setting,
    pub(crate) page: Category,
    pub(crate) caption: &'static str,
    pub(crate) help: &'static str,
}

macro_rules! row {
    ($page:ident, $kind:ident($id:ident), $name:literal) => {
        row!(
            $page,
            $kind($id),
            concat!("JIM:", $name),
            concat!("JIM:", $name, "Help")
        )
    };
    ($page:ident, $kind:ident($id:ident), $caption:expr, $help:expr) => {
        Row {
            setting: Setting::$kind($kind::$id),
            page: Category::$page,
            caption: $caption,
            help: $help,
        }
    };
}

pub(crate) const ROWS: &[Row] = {
    use LauncherCheckboxId as Checkbox;
    use LauncherComboId as List;
    use LauncherTrackbarId as Slider;
    &[
        row!(Display, List(Zoom), "Zoom"),
        row!(Display, List(Display), "Display"),
        row!(Display, List(GraphicsApi), "GraphicsApi"),
        row!(Display, List(ColorVision), "ColorVision"),
        row!(Display, Slider(HouseColorStrength), "HouseColorStrength"),
        row!(
            Display,
            Slider(Detail),
            "GUI:VisualDetails",
            "STT:MainOptSliderVisual"
        ),
        row!(Display, Checkbox(FullScreen), "FullScreen"),
        row!(Display, Checkbox(VSync), "VSync"),
        row!(
            Display,
            Checkbox(HighRefreshRateInBattle),
            "HighRefreshRateInBattle"
        ),
        row!(Display, Checkbox(OriginalShape), "OriginalShape"),
        row!(Display, Checkbox(PerformanceStats), "PerformanceStats"),
        row!(
            Gameplay,
            Slider(Difficulty),
            "GUI:Difficulty",
            "STT:MainOptSliderDifficulty"
        ),
        row!(Gameplay, Checkbox(ShiftQueue), "ShiftQueue"),
        row!(
            Gameplay,
            Checkbox(BuildingProductionQueue),
            "BuildingProductionQueue"
        ),
        row!(Gameplay, Checkbox(AutoRepair), "AutoRepair"),
        #[cfg(target_os = "android")]
        row!(Gameplay, Checkbox(Ra2Mode), "Ra2Mode"),
        row!(Gameplay, List(Ares), "AresSetting"),
        row!(Gameplay, List(Kratos), "KratosSetting"),
        row!(Extensions, List(Npatch), "NPatchSetting"),
        row!(
            Gameplay,
            Checkbox(CustomEndGameBanner),
            "CustomEndGameBanner"
        ),
        row!(Gameplay, Checkbox(CustomEndGameScore), "CustomEndGameScore"),
        row!(Gameplay, Checkbox(CustomEndGameMovie), "CustomEndGameMovie"),
        row!(Gameplay, Checkbox(CommanderFeedback), "CommanderFeedback"),
        row!(Interface, List(Sidebar), "Sidebar"),
        row!(Interface, List(SidebarColumns), "SidebarColumns"),
        row!(Interface, Checkbox(HdRadar), "HdRadar"),
        row!(Interface, Checkbox(SmoothSidebar), "SmoothSidebar"),
        row!(Interface, List(HealthBars), "HealthBars"),
        row!(
            Interface,
            Checkbox(Tooltips),
            "GUI:Tooltips",
            "STT:MainOptCBoxTooltips"
        ),
        row!(
            Interface,
            Checkbox(TargetLines),
            "GUI:TargetLines",
            "STT:MainOptCBoxTargetLines"
        ),
        row!(
            Interface,
            Checkbox(ShowHidden),
            "GUI:ShowHidden",
            "STT:MainOptCBoxHidden"
        ),
        row!(
            Interface,
            Checkbox(CompactSuperTimers),
            "CompactSuperTimers"
        ),
        row!(
            Interface,
            Checkbox(GroupedSuperTimers),
            "GroupedSuperTimers"
        ),
        row!(Interface, Checkbox(DetailedEvaText), "DetailedEvaText"),
        row!(Interface, Checkbox(ConvenienceHelp), "ConvenienceHelp"),
        row!(Audio, List(AudioOutput), "AudioOutput"),
        row!(
            Audio,
            Slider(Score),
            "GUI:MusicVolume",
            "STT:MainOptSliderMusic"
        ),
        row!(
            Audio,
            Slider(Sound),
            "GUI:SoundVolume",
            "STT:MainOptSliderSound"
        ),
        row!(
            Audio,
            Slider(Voice),
            "GUI:VoiceVolume",
            "STT:MainOptSliderVoice"
        ),
        row!(
            Controls,
            Slider(Scroll),
            "GUI:ScrollRate",
            "STT:MainOptSliderScroll"
        ),
        row!(Controls, Checkbox(RightClickOrders), "RightClickOrders"),
        row!(Controls, Checkbox(MinimapBeacons), "MinimapBeacons"),
        row!(Controls, Checkbox(MouseWheelZoom), "MouseWheelZoom"),
        #[cfg(target_os = "android")]
        row!(Controls, Checkbox(TouchControls), "TouchControls"),
        row!(Controls, Checkbox(LockCursor), "LockCursor"),
        row!(General, List(Language), "Language"),

        row!(General, List(HdLook), "HdLook"),
        row!(General, Checkbox(YrOriginalStyle), "YrOriginalStyle"),
        row!(
            General,
            Checkbox(RenderInterpolation),
            "RenderInterpolation"
        ),
        row!(General, Checkbox(SmoothOnlineMenus), "SmoothOnlineMenus"),
        row!(General, Checkbox(WideMainMenu), "WideMainMenu"),
        row!(General, Checkbox(HdMapPreviews), "HdMapPreviews"),
        row!(General, Checkbox(ShowStringKeys), "ShowStringKeys"),

        row!(
            GameControls,
            Slider(GameSpeed),
            "",
            "STT:GameOptSliderSpeed"
        ),
    ]
};

const GAME_CONTROLS: [Setting; 8] = {
    use LauncherCheckboxId as Check;
    use LauncherTrackbarId as Slider;
    [
        Setting::Slider(Slider::GameSpeed),
        Setting::Slider(Slider::Scroll),
        Setting::Slider(Slider::Score),
        Setting::Slider(Slider::Sound),
        Setting::Slider(Slider::Voice),
        Setting::Checkbox(Check::TargetLines),
        Setting::Checkbox(Check::ShowHidden),
        Setting::Checkbox(Check::Tooltips),
    ]
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Display,
    Gameplay,
    Interface,
    Audio,
    Controls,
    General,
    LauncherMain,
    Enhancements,

    Experimental,
    Extensions,

    GameControls,
}

impl Category {

    pub(crate) const ALL: [Self; 6] = [
        Self::Display,
        Self::Gameplay,
        Self::Interface,
        Self::Audio,
        Self::Controls,
        Self::General,
    ];

    pub(crate) fn settings(self) -> Vec<Setting> {
        let rows = ROWS
            .iter()
            .filter(|row| row.page == self && self != Self::GameControls)
            .map(|row| row.setting);
        let game_controls = GAME_CONTROLS
            .into_iter()
            .filter(|_| self == Self::GameControls);
        rows.chain(game_controls)
            .filter(|setting| setting.available())
            .collect()
    }

    pub(crate) const fn heading(self) -> &'static str {
        match self {
            Self::Display => "GUI:DisplayOptions",
            Self::Gameplay => "GUI:GameOptions",
            Self::Interface => "GUI:UIOptions",
            Self::Audio => "GUI:AudioOptions",
            Self::Controls => "JIM:Controls",
            Self::General => "JIM:General",
            Self::LauncherMain => "GUI:OptionsMenu",
            Self::Enhancements => "JIM:Enhancements",
            Self::Experimental => "JIM:Experimental",
            Self::Extensions => "JIM:ExtensionsOptions",
            Self::GameControls => "GUI:GameControls",
        }
    }

    pub(crate) const fn help(self) -> Option<&'static str> {
        match self {
            Self::Display => Some("JIM:DisplayPageHelp"),
            Self::Gameplay => Some("JIM:GameplayPageHelp"),
            Self::Interface => Some("JIM:InterfacePageHelp"),
            Self::Audio => Some("JIM:AudioPageHelp"),
            Self::Controls => Some("JIM:ControlsPageHelp"),
            Self::General => Some("JIM:GeneralPageHelp"),
            Self::Enhancements => Some("JIM:EnhancementsHelp"),
            Self::Experimental => Some("JIM:ExperimentalHelp"),
            Self::Extensions => Some("JIM:ExtensionsOptionsHelp"),
            Self::LauncherMain | Self::GameControls => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]

pub(crate) enum LauncherOptionsEvent {
    ZoomSelected(Zoom),
    SidebarSelected(SidebarSize),
    SidebarColumnsSelected(SidebarColumns),
    HealthBarModeSelected(HealthBarMode),

    AresSelected(crate::util::ares_launch::AresSetting),

    KratosSelected(crate::util::kratos_launch::KratosSetting),
    NpatchSelected(crate::util::npatch_launch::NpatchSetting),

    GraphicsApiSelected(GraphicsApi),
    ColorVisionModeSelected(ColorVisionMode),

    HdLookSelected(HdLook),
    DisplaySelected(DisplayTarget),

    AudioOutputSelected(String),

    LanguageSelected(String),

    Toggled(LauncherCheckboxId, bool),

    SetWindowSizeRequested,

    HouseColorStrengthChanged(u8),
    ScorePreview(f32),
    SoundPreview(f32),
    VoicePreview(f32),

    InGameKeyboardRequested,
    InGameSoundRequested,

    EditLayoutRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]

pub(crate) enum LauncherParentResult {
    Back,
    Keyboard,

    Mods,
    Terminal,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LauncherOptionsFrameOutput {

    pub(crate) cues: Vec<PageCue>,
    pub(crate) events: Vec<LauncherOptionsEvent>,
    pub(crate) result: Option<LauncherParentResult>,

    pub(crate) check_for_updates: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LauncherOptionsValues {
    pub(crate) checks: [bool; LauncherCheckboxId::COUNT],

    pub(crate) positions: [u8; LauncherTrackbarId::COUNT],
    pub(crate) sidebar: SidebarSize,
    pub(crate) sidebar_columns: SidebarColumns,
    pub(crate) health_bars: HealthBarMode,
    pub(crate) ares: crate::util::ares_launch::AresSetting,
    pub(crate) kratos: crate::util::kratos_launch::KratosSetting,
    pub(crate) npatch: crate::util::npatch_launch::NpatchSetting,

    pub(crate) graphics_api: GraphicsApi,
    pub(crate) color_vision: ColorVisionMode,

    pub(crate) hd_look: HdLook,

    pub(crate) hd_look_available: bool,
}

impl Default for LauncherOptionsValues {
    fn default() -> Self {
        use LauncherCheckboxId as C;
        let mut checks = [false; C::COUNT];
        for on in [
            C::Tooltips,
            C::TargetLines,
            C::VSync,
            C::RenderInterpolation,
            C::HdMapPreviews,
            C::CommanderFeedback,
            #[cfg(target_os = "android")]
            C::TouchControls,
        ] {
            checks[on as usize] = true;
        }
        Self {
            checks,
            positions: [1, 1, 3, 4, 7, 7, 0, 0, 0],
            sidebar: SidebarSize::default(),
            sidebar_columns: SidebarColumns::default(),
            health_bars: HealthBarMode::default(),
            ares: Default::default(),
            kratos: Default::default(),
            npatch: Default::default(),
            graphics_api: GraphicsApi::default(),
            color_vision: ColorVisionMode::default(),
            hd_look: HdLook::default(),
            hd_look_available: false,
        }
    }
}

impl Index<LauncherCheckboxId> for LauncherOptionsValues {
    type Output = bool;
    fn index(&self, id: LauncherCheckboxId) -> &bool {
        &self.checks[id as usize]
    }
}

impl IndexMut<LauncherCheckboxId> for LauncherOptionsValues {
    fn index_mut(&mut self, id: LauncherCheckboxId) -> &mut bool {
        &mut self.checks[id as usize]
    }
}

impl Index<LauncherTrackbarId> for LauncherOptionsValues {
    type Output = u8;
    fn index(&self, id: LauncherTrackbarId) -> &u8 {
        &self.positions[id as usize]
    }
}

impl IndexMut<LauncherTrackbarId> for LauncherOptionsValues {
    fn index_mut(&mut self, id: LauncherTrackbarId) -> &mut u8 {
        &mut self.positions[id as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LauncherOptionsPacked {
    pub(crate) detail_level: i32,
    pub(crate) difficulty: i32,
    pub(crate) unit_action_lines: bool,
    pub(crate) show_hidden: bool,
    pub(crate) tooltips: bool,
    pub(crate) scroll_rate: i32,
    pub(crate) score_volume: f32,
    pub(crate) sound_volume: f32,
    pub(crate) voice_volume: f32,
}

pub(crate) fn admitted_initial_position(requested: i64, maximum: u8) -> u8 {
    u8::try_from(requested)
        .ok()
        .filter(|value| *value <= maximum)
        .unwrap_or(0)
}

pub(crate) fn admitted_volume_position(volume: f32) -> u8 {
    let request = f64::from(volume) * 10.0 + 0.5;
    if !request.is_finite() {
        return 0;
    }
    admitted_initial_position(request.trunc() as i64, 10)
}

#[derive(Debug)]
pub(crate) struct OptionsDialogState {
    labels: LauncherOptionsLabels,
    values: LauncherOptionsValues,
    zoom: Zoom,

    displays: Vec<DisplayChoice>,
    display: DisplayTarget,

    languages: Vec<crate::i18n::LanguageChoice>,
    language: String,

    audio_outputs: Vec<AudioOutputChoice>,
    audio_output_default: Option<AudioOutputChoice>,
    audio_output: String,

    audio_outputs_next_ms: u64,

    launch_window_size: (u32, u32),

    game_speed_caption: String,
    game_speed_names: Vec<String>,
    in_game_sound_label: String,

    in_match: bool,
    launcher_audio_available: bool,
    pending_cues: Vec<PageCue>,
    pending_events: Vec<LauncherOptionsEvent>,
    pending_result: Option<LauncherParentResult>,

    category: Category,
    pending_update_check: bool,

    shell: shell::ShellGui,
}

impl Default for OptionsDialogState {
    fn default() -> Self {
        let labels = LauncherOptionsLabels::resolve(&|_| None);
        Self::new(
            labels,
            LauncherOptionsValues::default(),
            Zoom::Auto,
            false,
            Vec::new(),
            DisplayTarget::Auto,
        )
    }
}

impl OptionsDialogState {

    pub(crate) fn new(
        labels: LauncherOptionsLabels,
        mut values: LauncherOptionsValues,
        zoom: Zoom,
        launcher_audio_available: bool,
        displays: Vec<DisplayChoice>,
        display: DisplayTarget,
    ) -> Self {
        use LauncherTrackbarId as Slider;
        for id in [
            Slider::Detail,
            Slider::Difficulty,
            Slider::Scroll,
            Slider::Score,
            Slider::Sound,
            Slider::Voice,
        ] {
            values[id] = admitted_initial_position(i64::from(values[id]), id.maximum());
        }

        let strength = Slider::HouseColorStrength;
        values[strength] = values[strength].min(strength.maximum());
        Self {
            labels,
            values,
            zoom,
            displays,
            display,
            languages: Vec::new(),
            language: String::new(),
            audio_outputs: Vec::new(),
            audio_output_default: None,
            audio_output: String::new(),
            audio_outputs_next_ms: 0,
            launch_window_size: (0, 0),
            game_speed_caption: String::new(),
            game_speed_names: Vec::new(),
            in_game_sound_label: String::new(),
            in_match: false,
            launcher_audio_available,
            pending_cues: Vec::new(),
            pending_events: Vec::new(),
            pending_result: None,
            category: Category::ALL[0],
            pending_update_check: false,
            shell: shell::ShellGui::default(),
        }
    }

    pub(crate) fn set_languages(
        &mut self,
        languages: Vec<crate::i18n::LanguageChoice>,
        language: String,
    ) {
        self.languages = languages;
        self.language = language;
    }

    pub(crate) fn set_audio_outputs(
        &mut self,
        outputs: Vec<AudioOutputChoice>,
        default: Option<AudioOutputChoice>,
        saved: String,
    ) {
        self.audio_outputs = outputs;
        self.audio_output_default = default;
        self.audio_output = saved;
    }

    pub(crate) fn audio_outputs_due(&mut self, now_ms: u64) -> bool {
        if now_ms < self.audio_outputs_next_ms {
            return false;
        }
        self.audio_outputs_next_ms = now_ms.saturating_add(AUDIO_OUTPUTS_REFRESH_MS);
        true
    }

    pub(crate) fn audio_output_choices(&self) -> Vec<String> {
        let listed = self.audio_outputs.iter().map(|output| output.id.clone());
        let missing = (!self.audio_output.is_empty()
            && !self
                .audio_outputs
                .iter()
                .any(|output| output.id == self.audio_output))
        .then(|| self.audio_output.clone());
        std::iter::once(String::new())
            .chain(listed)
            .chain(missing)
            .collect()
    }

    pub(crate) fn audio_output_label(&self, id: &str, short: bool) -> String {
        let name =
            |output: &AudioOutputChoice| if short { &output.short } else { &output.name }.clone();
        if id.is_empty() {
            return match &self.audio_output_default {
                Some(output) => {
                    crate::i18n::tr_fill("JIM:AudioOutputDefault", &[("name", &name(output))])
                }
                None => crate::i18n::tr("JIM:AudioOutputSystemDefault"),
            };
        }
        self.audio_outputs
            .iter()
            .find(|output| output.id == id)
            .map_or_else(|| crate::i18n::tr("JIM:AudioOutputMissing"), name)
    }

    pub(crate) fn audio_output(&self) -> &str {
        &self.audio_output
    }

    pub(crate) fn set_launch_window_size(&mut self, size: (u32, u32)) {
        self.launch_window_size = size;
    }

    pub(crate) fn set_labels(&mut self, labels: LauncherOptionsLabels) {
        self.labels = labels;
    }

    fn text(&self, key: &str) -> std::borrow::Cow<'_, str> {
        if key.starts_with("JIM:") {
            crate::i18n::tr(key).into()
        } else {
            self.labels.get(key).into()
        }
    }

    pub(crate) const fn trackbar_enabled(&self, id: LauncherTrackbarId) -> bool {
        (!id.is_audio() || self.launcher_audio_available) && !(self.in_match && id.fixed_in_match())
    }

    pub(crate) const fn button_enabled(&self, id: LauncherButton) -> bool {
        match id {
            LauncherButton::InGameSound => self.launcher_audio_available,
            LauncherButton::CheckForUpdates => !self.in_match,
            LauncherButton::EditLayout => self.in_match,
            _ => true,
        }
    }

    pub(crate) fn pack(&self) -> LauncherOptionsPacked {
        use LauncherCheckboxId as C;
        use LauncherTrackbarId as S;
        let v = &self.values;
        LauncherOptionsPacked {
            detail_level: if v[S::Detail] == 0 { 0 } else { 2 },
            difficulty: i32::from(v[S::Difficulty]),
            unit_action_lines: v[C::TargetLines],
            show_hidden: v[C::ShowHidden],
            tooltips: v[C::Tooltips],
            scroll_rate: 6 - i32::from(v[S::Scroll]),
            score_volume: f32::from(v[S::Score]) * 0.1,
            sound_volume: f32::from(v[S::Sound]) * 0.1,
            voice_volume: f32::from(v[S::Voice]) * 0.1,
        }
    }

    pub(crate) fn set_in_game_controls(
        &mut self,
        speed_caption: String,
        speed_names: Vec<String>,
        speed_position: u8,
        sound_label: String,
    ) {
        let speed = LauncherTrackbarId::GameSpeed;
        self.game_speed_caption = speed_caption;
        self.game_speed_names = speed_names;
        self.values[speed] =
            admitted_initial_position(speed_position.into(), self.trackbar_maximum(speed));
        self.in_game_sound_label = sound_label;
        self.in_match = true;
    }

    fn trackbar_maximum(&self, id: LauncherTrackbarId) -> u8 {
        match id {
            LauncherTrackbarId::GameSpeed if !self.game_speed_names.is_empty() => {
                u8::try_from(self.game_speed_names.len() - 1)
                    .map_or(id.maximum(), |last| last.min(id.maximum()))
            }
            _ => id.maximum(),
        }
    }

    pub(crate) fn trackbar_position(&self, id: LauncherTrackbarId) -> u8 {
        if id == LauncherTrackbarId::SidebarColumns {
            return (self.values.sidebar_columns.count() - 2) as u8;
        }
        self.values[id]
    }

    fn set_trackbar_position(&mut self, id: LauncherTrackbarId, position: u8) {
        if position > self.trackbar_maximum(id)
            || !self.trackbar_enabled(id)
            || self.trackbar_position(id) == position
        {
            return;
        }
        if id != LauncherTrackbarId::SidebarColumns {
            self.values[id] = position;
        }
        let volume = f32::from(position) * 0.1;

        let event = match id {
            LauncherTrackbarId::Score => LauncherOptionsEvent::ScorePreview(volume),
            LauncherTrackbarId::Sound => LauncherOptionsEvent::SoundPreview(volume),
            LauncherTrackbarId::Voice => LauncherOptionsEvent::VoicePreview(volume),
            LauncherTrackbarId::SidebarColumns => {
                self.pending_cues.push(PageCue::ListClick);
                let columns = SidebarColumns::ALL[usize::from(position)];
                self.values.sidebar_columns = columns;
                LauncherOptionsEvent::SidebarColumnsSelected(columns)
            }

            id => {
                self.pending_cues.push(PageCue::ListClick);
                if id != LauncherTrackbarId::HouseColorStrength {
                    return;
                }
                LauncherOptionsEvent::HouseColorStrengthChanged(
                    position + crate::rules::house_colors::STRENGTH_MIN,
                )
            }
        };
        self.pending_events.push(event);
    }

    pub(crate) fn shell_checkbox_checked(&self, id: LauncherCheckboxId) -> bool {
        self.values[id]
    }

    fn set_checkbox(&mut self, id: LauncherCheckboxId, checked: bool) {
        self.values[id] = checked;
        if id.publishes() {
            self.pending_events
                .push(LauncherOptionsEvent::Toggled(id, checked));
        }
    }

    pub(crate) fn sync_full_screen(&mut self, full_screen: bool) {
        self.values[LauncherCheckboxId::FullScreen] = full_screen;
    }

    pub(crate) fn sync_performance_stats(&mut self, shown: bool) {
        self.values[LauncherCheckboxId::PerformanceStats] = shown;
    }

    fn publish(&mut self, event: LauncherOptionsEvent) {
        use LauncherOptionsEvent as E;
        let v = &mut self.values;
        match &event {
            E::ZoomSelected(zoom) => self.zoom = *zoom,
            E::SidebarSelected(size) => v.sidebar = *size,
            E::SidebarColumnsSelected(columns) => v.sidebar_columns = *columns,
            E::HealthBarModeSelected(mode) => v.health_bars = *mode,
            E::AresSelected(setting) => v.ares = *setting,
            E::KratosSelected(setting) => v.kratos = *setting,
            E::NpatchSelected(setting) => v.npatch = *setting,
            E::GraphicsApiSelected(api) => v.graphics_api = *api,
            E::ColorVisionModeSelected(mode) => v.color_vision = *mode,
            E::HdLookSelected(look) => v.hd_look = *look,
            E::DisplaySelected(display) if *display == self.display => return,
            E::DisplaySelected(display) => self.display = display.clone(),
            E::AudioOutputSelected(id) if *id == self.audio_output => return,
            E::AudioOutputSelected(id) => self.audio_output = id.clone(),
            E::LanguageSelected(tag) if *tag == self.language => return,
            E::LanguageSelected(tag) => self.language = tag.clone(),
            _ => {}
        }
        self.pending_events.push(event);
    }

    pub(crate) fn display_choices(&self) -> Vec<DisplayTarget> {
        std::iter::once(DisplayTarget::Auto)
            .chain(
                self.displays
                    .iter()
                    .map(|choice| DisplayTarget::Fixed(choice.id.clone())),
            )
            .collect()
    }

    pub(crate) fn request_result(&mut self, result: LauncherParentResult) {
        if !self.requested() {
            self.pending_result = Some(result);
        }
    }

    pub(crate) const fn category(&self) -> Category {
        self.category
    }

    pub(crate) fn select_category(&mut self, category: Category) {
        if self.category == category {
            return;
        }
        self.category = category;
        self.shell.clear();
    }

    pub(crate) fn request_update_check(&mut self) {
        if !self.requested() {
            self.pending_update_check = true;
        }
    }

    fn requested(&self) -> bool {
        self.pending_result.is_some() || self.pending_update_check
    }

    pub(crate) fn drain_output(&mut self) -> LauncherOptionsFrameOutput {
        LauncherOptionsFrameOutput {
            cues: std::mem::take(&mut self.pending_cues),
            events: std::mem::take(&mut self.pending_events),
            result: self.pending_result.take(),
            check_for_updates: std::mem::take(&mut self.pending_update_check),
        }
    }

    pub(crate) fn house_color_strength(&self) -> u8 {
        self.values[LauncherTrackbarId::HouseColorStrength]
            + crate::rules::house_colors::STRENGTH_MIN
    }
}

#[cfg(test)]
impl OptionsDialogState {

    pub(crate) fn select_display(&mut self, display: DisplayTarget) {
        if self.display_choices().contains(&display) {
            self.publish(LauncherOptionsEvent::DisplaySelected(display));
        }
    }

    pub(crate) fn displays(&self) -> &[DisplayChoice] {
        &self.displays
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::assets::csf_file::CsfFile;
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    use crate::ui::shell::geom::RectPx;

    fn drained(state: &mut OptionsDialogState) -> (Vec<PageCue>, Vec<LauncherOptionsEvent>) {
        let output = state.drain_output();
        (output.cues, output.events)
    }

    fn labels() -> LauncherOptionsLabels {
        LauncherOptionsLabels::resolve(&|_| None)
    }

    fn state(audio: bool) -> OptionsDialogState {
        OptionsDialogState::new(
            labels(),
            LauncherOptionsValues::default(),
            Zoom::Percent(200),
            audio,
            Vec::new(),
            DisplayTarget::Auto,
        )
    }

    fn page(category: Category) -> LauncherOptionsLayout {
        LauncherOptionsLayout::new(800, 600, category)
    }

    fn checkbox(layout: &LauncherOptionsLayout, id: LauncherCheckboxId) -> RectPx {
        layout.checkbox_rect(id).unwrap()
    }

    fn click_display_box(state: &mut OptionsDialogState, id: LauncherCheckboxId) {
        let layout = page(Category::Display);
        let rect = checkbox(&layout, id);
        state.shell_mouse_down(rect.x + 5, rect.y + 5, &layout);
        state.shell_mouse_up(rect.x + 5, rect.y + 5, &layout);
    }

    fn build_single_label_csf(label: &str, value: &str) -> Vec<u8> {
        let encoded_value: Vec<u8> = value
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .map(|byte| !byte)
            .collect();
        let mut data = Vec::new();
        data.extend_from_slice(&0x4353_4620_u32.to_le_bytes());
        data.extend_from_slice(&3_u32.to_le_bytes());
        data.extend_from_slice(&1_u32.to_le_bytes());
        data.extend_from_slice(&1_u32.to_le_bytes());
        data.extend_from_slice(&0_u32.to_le_bytes());
        data.extend_from_slice(&0_u32.to_le_bytes());
        data.extend_from_slice(&0x4C42_4C20_u32.to_le_bytes());
        data.extend_from_slice(&1_u32.to_le_bytes());
        data.extend_from_slice(&(label.len() as u32).to_le_bytes());
        data.extend_from_slice(label.as_bytes());
        data.extend_from_slice(&0x5354_5220_u32.to_le_bytes());
        data.extend_from_slice(&(value.encode_utf16().count() as u32).to_le_bytes());
        data.extend_from_slice(&encoded_value);
        data
    }

    #[test]
    fn loaded_nonempty_csf_missing_launcher_key_uses_local_fallback() {
        let csf = CsfFile::from_bytes(&build_single_label_csf(
            "GUI:OptionsMenu",
            "Localized Options",
        ))
        .unwrap();
        assert!(!csf.is_empty());
        let labels = LauncherOptionsLabels::resolve(&|key| csf.get(key).map(str::to_owned));
        assert_eq!(labels.get("GUI:OptionsMenu"), "Localized Options");
        assert_eq!(labels.get("GUI:MainMenu"), "Main Menu");
        assert_eq!(csf.text("GUI:MainMenu"), "MISSING:'GUI:MainMenu'");
    }

    #[test]
    fn house_color_strength_stays_on_the_supported_range() {
        use crate::rules::house_colors::{STRENGTH_MAX, STRENGTH_RETAIL};
        let mut values = LauncherOptionsValues::default();

        values[LauncherTrackbarId::HouseColorStrength] = 200;
        let mut state = OptionsDialogState::new(
            labels(),
            values,
            Zoom::Auto,
            true,
            Vec::new(),
            DisplayTarget::Auto,
        );
        assert_eq!(state.house_color_strength(), STRENGTH_MAX);
        state.set_trackbar_position(LauncherTrackbarId::HouseColorStrength, 4);
        assert_eq!(state.house_color_strength(), STRENGTH_RETAIL + 4);

        state.set_trackbar_position(LauncherTrackbarId::HouseColorStrength, 10);
        assert_eq!(state.house_color_strength(), STRENGTH_RETAIL + 4);

        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ListClick],
                vec![LauncherOptionsEvent::HouseColorStrengthChanged(
                    STRENGTH_RETAIL + 4
                )]
            )
        );
    }

    #[test]
    fn captions_name_the_position_from_the_start_and_only_changes_click() {
        let mut values = LauncherOptionsValues::default();
        values[LauncherTrackbarId::Detail] = 0;
        values[LauncherTrackbarId::Difficulty] = 2;
        values[LauncherTrackbarId::Scroll] = 0;
        let mut state = OptionsDialogState::new(
            labels(),
            values,
            Zoom::Auto,
            true,
            Vec::new(),
            DisplayTarget::Auto,
        );

        assert_eq!(state.slider_step(LauncherTrackbarId::Detail), "Low");
        assert_eq!(state.slider_step(LauncherTrackbarId::Difficulty), "Hard");
        assert_eq!(state.slider_step(LauncherTrackbarId::Scroll), "Slowest");

        state.set_trackbar_position(LauncherTrackbarId::Detail, 1);
        state.set_trackbar_position(LauncherTrackbarId::Difficulty, 2);
        state.set_trackbar_position(LauncherTrackbarId::Scroll, 6);
        assert_eq!(state.slider_step(LauncherTrackbarId::Detail), "High");
        assert_eq!(
            state.slider_step(LauncherTrackbarId::Difficulty),
            "Hard",
            "an unchanged move"
        );
        assert_eq!(state.slider_step(LauncherTrackbarId::Scroll), "Fastest");
        assert_eq!(
            drained(&mut state),
            (vec![PageCue::ListClick, PageCue::ListClick], vec![])
        );
    }

    #[test]
    fn initial_control_requests_reject_out_of_range_and_nonfinite_volume() {
        assert_eq!(admitted_initial_position(-1, 6), 0);
        assert_eq!(admitted_initial_position(7, 6), 0);
        assert_eq!(admitted_initial_position(6, 6), 6);
        assert_eq!(admitted_volume_position(0.74), 7);
        assert_eq!(admitted_volume_position(0.75), 8);
        assert_eq!(admitted_volume_position(-0.2), 0);
        assert_eq!(admitted_volume_position(1.1), 0);
        assert_eq!(admitted_volume_position(f32::NAN), 0);
        assert_eq!(admitted_volume_position(f32::INFINITY), 0);
    }

    #[test]
    fn thumb_down_captures_without_jump_and_captured_motion_is_x_only() {
        let mut state = state(true);
        let layout = page(Category::Gameplay);
        let id = LauncherTrackbarId::Difficulty;
        let rect = layout.trackbar_rect(id).unwrap();
        let before = state.trackbar_position(id);
        let left = state.shell_trackbar_thumb_left(id, rect, layout.scale);
        let y = rect.y + rect.h - 1;
        state.shell_mouse_down(rect.x + left + 5, y, &layout);
        assert_eq!(state.trackbar_position(id), before);
        assert_eq!(state.shell_trackbar_hold(), Some((id, true)));
        state.shell_mouse_move(rect.x + rect.w - 1, y - 400, &layout);
        assert_eq!(state.trackbar_position(id), 2);
        state.shell_mouse_up(rect.x + rect.w - 1, y - 400, &layout);
        assert_eq!(state.shell_trackbar_hold(), None);
    }

    #[test]
    fn rail_jump_has_lower_strip_gate_and_holds_without_drag() {
        let mut state = state(true);
        let layout = page(Category::Controls);
        let id = LauncherTrackbarId::Scroll;
        let rect = layout.trackbar_rect(id).unwrap();
        let held = Some((id, false));
        let x = rect.x + rect.w - 2;
        state.shell_mouse_down(x, rect.y + rect.h - 18, &layout);
        assert_eq!(state.trackbar_position(id), 3, "strict lower edge rejects");
        assert_eq!(state.shell_trackbar_hold(), held);
        state.shell_mouse_up(x, rect.y + rect.h - 18, &layout);
        state.shell_mouse_down(x, rect.y + rect.h - 17, &layout);
        assert_eq!(state.trackbar_position(id), 6);
        assert_eq!(state.shell_trackbar_hold(), held);
        state.shell_mouse_move(rect.x, rect.y + rect.h - 17, &layout);
        assert_eq!(state.trackbar_position(id), 6);
    }

    #[test]
    fn common_audio_gate_rejects_every_audio_input_without_mutation() {
        let mut state = state(false);
        let before = state.values;
        let layout = page(Category::Audio);
        for id in [
            LauncherTrackbarId::Score,
            LauncherTrackbarId::Sound,
            LauncherTrackbarId::Voice,
        ] {
            let rect = layout.trackbar_rect(id).unwrap();
            let (x, y) = (rect.x + 67, rect.y + rect.h - 1);
            state.shell_mouse_down(x, y, &layout);
            state.shell_mouse_move(x, y, &layout);
            state.shell_mouse_up(x, y, &layout);
        }
        assert_eq!(state.values, before);
        assert!(state.drain_output().events.is_empty());
    }

    #[test]
    fn the_in_game_speed_slider_ends_at_its_last_named_speed() {
        let mut dialog = state(true);
        let names = (0..=5).map(|position| position.to_string()).collect();
        dialog.set_in_game_controls(String::new(), names, 4, String::new());
        let speed = LauncherTrackbarId::GameSpeed;
        dialog.set_trackbar_position(speed, 6);
        assert_eq!(dialog.trackbar_position(speed), 4, "past the lobby's");
        dialog.set_trackbar_position(speed, 5);
        assert_eq!(dialog.trackbar_position(speed), 5);
    }

    #[test]
    fn a_match_greys_what_it_keeps_and_ignores_presses_on_it() {
        let mut main_menu = state(true);
        let mut in_match = state(true);
        in_match.set_in_game_controls(String::new(), Vec::new(), 0, String::new());
        let before = in_match.values;
        for (category, id) in [
            (Category::Gameplay, LauncherTrackbarId::Difficulty),
            (Category::Display, LauncherTrackbarId::HouseColorStrength),
        ] {

            let layout = page(category);
            let rect = layout.trackbar_rect(id).unwrap();
            let (x, y) = (
                rect.x + rect.w - 1 - id.plaque_reserve(),
                rect.y + rect.h - 1,
            );
            for dialog in [&mut in_match, &mut main_menu] {
                dialog.shell_mouse_down(x, y, &layout);
                dialog.shell_mouse_up(x, y, &layout);
            }
            assert!(!in_match.trackbar_enabled(id) && main_menu.trackbar_enabled(id));
            assert_ne!(
                main_menu.trackbar_position(id),
                in_match.trackbar_position(id),
                "{id:?}"
            );
        }
        assert_eq!(in_match.values, before);
        assert!(in_match.drain_output().events.is_empty());
        assert!(!in_match.button_enabled(LauncherButton::CheckForUpdates));
        assert!(main_menu.button_enabled(LauncherButton::CheckForUpdates));

        let layout = page(Category::Gameplay);
        let rect = checkbox(&layout, LauncherCheckboxId::ShiftQueue);
        in_match.shell_mouse_down(rect.x + 5, rect.y + 5, &layout);
        assert_ne!(
            in_match.values[LauncherCheckboxId::ShiftQueue],
            before[LauncherCheckboxId::ShiftQueue]
        );
    }

    #[test]
    fn checkbox_hit_is_strict_icon_square_and_cue_follows_toggle() {
        let mut state = state(true);
        let layout = page(Category::Interface);
        let rect = checkbox(&layout, LauncherCheckboxId::Tooltips);
        let click = |state: &mut OptionsDialogState, x, y| {
            state.shell_mouse_down(rect.x + x, rect.y + y, &layout);
            state.shell_mouse_up(rect.x + x, rect.y + y, &layout);
        };
        assert!(state.values[LauncherCheckboxId::Tooltips]);
        click(&mut state, 17, rect.h - 1);
        assert!(!state.values[LauncherCheckboxId::Tooltips]);
        assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], vec![]));
        click(&mut state, 18, 5);
        click(&mut state, 80, 5);
        assert!(!state.values[LauncherCheckboxId::Tooltips]);
        assert_eq!(drained(&mut state), (vec![], vec![]));
    }

    #[test]
    fn combo_cues_then_toggles_from_anywhere_on_its_face() {
        use LauncherComboId::{Sidebar, Zoom as ZoomList};
        let mut state = state(true);
        let layout = page(Category::Display);
        let face = layout.combo_rect(ZoomList).unwrap();
        let press = |state: &mut OptionsDialogState, layout: &LauncherOptionsLayout, x, y| {
            state.shell_mouse_down(x, y, layout);
            state.shell_mouse_up(x, y, layout);
        };
        press(&mut state, &layout, face.x + 4, face.y + 5);
        assert_eq!(
            state.shell_open_list(),
            Some(ZoomList),
            "the face opens the list, not only the arrow"
        );
        assert_eq!(drained(&mut state), (vec![PageCue::ComboOpen], vec![]));
        press(&mut state, &layout, face.x + 161, face.y + 5);
        assert_eq!(state.shell_open_list(), None, "a second press closes it");
        press(&mut state, &layout, face.x + 180, face.y + 5);
        assert_eq!(
            state.shell_open_list(),
            None,
            "outside the face does nothing"
        );
        press(&mut state, &layout, face.x + 161, face.y + 5);
        assert_eq!(state.shell_open_list(), Some(ZoomList));
        let _ = state.drain_output();
        let auto = state.shell_popup(&layout).unwrap().row_rect(0);
        press(&mut state, &layout, auto.x + 10, auto.y + 5);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(state.zoom, Zoom::Auto);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboClose],
                vec![LauncherOptionsEvent::ZoomSelected(Zoom::Auto)]
            )
        );

        let interface = page(Category::Interface).with_battle_frame((1920, 1080));
        let face = interface.combo_rect(Sidebar).unwrap();
        press(&mut state, &interface, face.x + 4, face.y + 5);
        assert_eq!(state.shell_open_list(), Some(Sidebar));
        let large = state.shell_popup(&interface).unwrap().row_rect(1);
        press(&mut state, &interface, large.x + 10, large.y + 5);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(state.values.sidebar, SidebarSize::Large);
        assert_eq!(state.zoom, Zoom::Auto);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboOpen, PageCue::ComboClose],
                vec![LauncherOptionsEvent::SidebarSelected(SidebarSize::Large)]
            )
        );

        use LauncherComboId::HealthBars as HealthBarsList;
        let face = interface.combo_rect(HealthBarsList).unwrap();
        press(&mut state, &interface, face.x + 4, face.y + 5);
        assert_eq!(state.shell_open_list(), Some(HealthBarsList));
        let always = state.shell_popup(&interface).unwrap().row_rect(1);
        press(&mut state, &interface, always.x + 10, always.y + 5);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(state.values.health_bars, HealthBarMode::Always);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboOpen, PageCue::ComboClose],
                vec![LauncherOptionsEvent::HealthBarModeSelected(
                    HealthBarMode::Always
                )]
            )
        );
    }

    #[test]
    fn graphics_api_list_publishes_its_pick_for_the_next_start() {
        let values: Vec<&str> = GraphicsApi::choices()
            .iter()
            .map(|api| api.ini_value())
            .collect();
        assert_eq!(values, ["auto", "dx12", "vulkan", "opengl"]);
        for api in GraphicsApi::choices() {
            assert_eq!(GraphicsApi::from_ini_value(api.ini_value()), api);
        }
        if !HAS_GRAPHICS_API {
            return;
        }
        use LauncherComboId::GraphicsApi as GraphicsApiList;
        let mut state = state(true);
        let display = page(Category::Display);
        let press = |state: &mut OptionsDialogState, layout: &LauncherOptionsLayout, x, y| {
            state.shell_mouse_down(x, y, layout);
            state.shell_mouse_up(x, y, layout);
        };
        let face = display.combo_rect(GraphicsApiList).unwrap();
        press(&mut state, &display, face.x + 4, face.y + 5);
        assert_eq!(state.shell_open_list(), Some(GraphicsApiList));
        let dx12 = state.shell_popup(&display).unwrap().row_rect(1);
        press(&mut state, &display, dx12.x + 10, dx12.y + 5);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(state.values.graphics_api, GraphicsApi::DirectX12);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboOpen, PageCue::ComboClose],
                vec![LauncherOptionsEvent::GraphicsApiSelected(
                    GraphicsApi::DirectX12
                )]
            )
        );
    }

    #[test]
    fn sidebar_sizes_need_a_640x480_frame_at_that_size() {
        use SidebarSize::{ExtraLarge, Large, Normal};
        assert_eq!(SidebarSize::choices(800, 600), [Normal]);
        assert_eq!(SidebarSize::choices(960, 720), [Normal, Large]);
        assert_eq!(
            SidebarSize::choices(1920, 1080),
            [Normal, Large, ExtraLarge]
        );

        assert_eq!(SidebarSize::choices(1720, 720), [Normal, Large]);

        assert_eq!(ExtraLarge.in_effect(1720, 720), Large);
        assert_eq!(ExtraLarge.percent(1720, 720), 150);
        assert_eq!(Large.percent(800, 600), 100);
        assert_eq!(ExtraLarge.percent(1920, 1080), 200);

        assert_eq!(SidebarSize::choices(0, 0), [Normal]);
        for size in [Normal, Large, ExtraLarge] {
            assert_eq!(SidebarSize::from_ini_value(size.ini_value()), size);
        }
        assert_eq!(SidebarSize::from_ini_value(175), Normal);
    }

    #[test]
    fn full_screen_box_reports_each_toggle_after_its_cue() {
        let mut state = state(true);
        click_display_box(&mut state, LauncherCheckboxId::FullScreen);
        let on = LauncherOptionsEvent::Toggled(LauncherCheckboxId::FullScreen, true);
        assert_eq!(
            drained(&mut state),
            (vec![PageCue::Checkbox], vec![on.clone()])
        );

        state.sync_full_screen(false);
        click_display_box(&mut state, LauncherCheckboxId::FullScreen);
        assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], vec![on]));

        assert_eq!(state.pack(), self::state(true).pack());
    }

    #[test]
    fn original_shape_box_reports_each_toggle_after_its_cue() {
        let mut state = state(true);
        for checked in [true, false] {
            click_display_box(&mut state, LauncherCheckboxId::OriginalShape);
            assert_eq!(state.values[LauncherCheckboxId::OriginalShape], checked);
            let event = LauncherOptionsEvent::Toggled(LauncherCheckboxId::OriginalShape, checked);
            assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], vec![event]));
        }

        click_display_box(&mut state, LauncherCheckboxId::OriginalShape);
        assert_eq!(state.pack(), self::state(true).pack());
    }

    #[test]
    fn zoom_steps_by_half_and_never_shows_less_than_640x480() {
        let percent = |zoom: Zoom, w, h| zoom.percent(w, h);

        assert_eq!(percent(Zoom::Auto, 800, 600), 100);
        assert_eq!(percent(Zoom::Auto, 1920, 1080), 100);
        assert_eq!(percent(Zoom::Auto, 1600, 1200), 200);
        assert_eq!(percent(Zoom::Auto, 3440, 1440), 200);
        assert_eq!(percent(Zoom::Auto, 3840, 2160), 300);

        assert_eq!(percent(Zoom::Percent(100), 3840, 2160), 100);
        assert_eq!(percent(Zoom::Percent(300), 3440, 1440), 300);
        assert_eq!(percent(Zoom::Percent(300), 1920, 1080), 200);
        assert_eq!(percent(Zoom::Percent(200), 1024, 768), 150);

        assert_eq!(percent(Zoom::Percent(300), 0, 0), 100);

        assert_eq!(Zoom::choices(800, 600), [Zoom::Auto, Zoom::Percent(100)]);
        assert_eq!(
            Zoom::choices(1920, 1080),
            [
                Zoom::Auto,
                Zoom::Percent(100),
                Zoom::Percent(150),
                Zoom::Percent(200)
            ]
        );
        let ultra = Zoom::choices(3840, 2160);
        assert_eq!(ultra.last(), Some(&Zoom::Percent(450)));
        for zoom in ultra {
            assert_eq!(Zoom::from_ini_value(zoom.ini_value()), zoom);
        }

        assert_eq!(Zoom::from_ini_value(2), Zoom::Percent(200));
        for unknown in [-1, 4, 99, 125, 10_050] {
            assert_eq!(Zoom::from_ini_value(unknown), Zoom::Auto);
        }
    }

    #[test]
    fn audio_changes_emit_preview_without_generic_click_and_pack_exact_values() {
        let mut state = state(true);
        state.set_trackbar_position(LauncherTrackbarId::Score, 0);
        state.set_trackbar_position(LauncherTrackbarId::Sound, 5);
        state.set_trackbar_position(LauncherTrackbarId::Voice, 6);
        assert_eq!(
            state.drain_output().events,
            [
                LauncherOptionsEvent::ScorePreview(0.0),
                LauncherOptionsEvent::SoundPreview(0.5),
                LauncherOptionsEvent::VoicePreview(0.6),
            ]
        );
        let packed = state.pack();
        assert_eq!(packed.detail_level, 2);
        assert_eq!(packed.difficulty, 1);
        assert_eq!(packed.scroll_rate, 3);
        assert_eq!(packed.score_volume.to_bits(), 0.0_f32.to_bits());
        assert_eq!(packed.sound_volume.to_bits(), 0.5_f32.to_bits());
        assert_eq!(packed.voice_volume.to_bits(), 0.6_f32.to_bits());
    }

    #[test]
    fn the_first_request_of_a_frame_wins_across_results_and_the_update_check() {
        let mut state = state(true);
        state.request_update_check();
        state.request_result(LauncherParentResult::Back);
        let output = state.drain_output();
        assert_eq!((output.result, output.check_for_updates), (None, true));
        state.request_result(LauncherParentResult::Keyboard);
        state.request_update_check();
        let output = state.drain_output();
        assert_eq!(
            (output.result, output.check_for_updates),
            (Some(LauncherParentResult::Keyboard), false)
        );
    }

    #[test]
    fn escape_is_no_event_and_first_parent_result_wins_one_frame() {
        let mut state = state(true);
        assert!(state.drain_output().events.is_empty());
        state.request_result(LauncherParentResult::Keyboard);
        state.request_result(LauncherParentResult::Back);
        assert_eq!(
            state.drain_output().result,
            Some(LauncherParentResult::Keyboard)
        );
        assert_eq!(state.drain_output().result, None);
    }

    fn display_settings() -> Vec<DisplayChoice> {
        vec![
            DisplayChoice {
                id: "\\\\.\\DISPLAY1".to_owned(),
                width: 1920,
                height: 1080,
                refresh_millihertz: Some(60_000),
            },
            DisplayChoice {
                id: "\\\\.\\DISPLAY2".to_owned(),
                width: 2560,
                height: 1440,
                refresh_millihertz: Some(143_999),
            },
            DisplayChoice {
                id: "\\\\.\\DISPLAY3".to_owned(),
                width: 800,
                height: 600,
                refresh_millihertz: None,
            },
        ]
    }

    #[test]
    fn display_rows_name_the_list_position_size_and_rate() {
        let choices = display_settings();

        assert_eq!(choices[0].label(1), "Screen 1: 1920x1080 60Hz");

        assert_eq!(choices[1].label(2), "Screen 2: 2560x1440 143Hz");

        assert_eq!(choices[2].label(3), "Screen 3: 800x600");
    }

    #[test]
    fn display_target_round_trips_through_its_ini_value() {
        assert_eq!(DisplayTarget::Auto.ini_value(), "");
        assert_eq!(DisplayTarget::from_ini_value(""), DisplayTarget::Auto);

        let named = DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned());
        assert_eq!(named.ini_value(), "\\\\.\\DISPLAY2");
        assert_eq!(
            DisplayTarget::from_ini_value(named.ini_value()),
            named,
            "a retained name survives a restart"
        );
    }

    #[test]
    fn display_list_offers_auto_then_every_attached_screen() {
        let mut state = OptionsDialogState::new(
            labels(),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            display_settings(),
            DisplayTarget::Auto,
        );
        assert_eq!(state.displays().len(), 3);
        assert_eq!(
            state.display_choices(),
            [
                DisplayTarget::Auto,
                DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned()),
                DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned()),
                DisplayTarget::Fixed("\\\\.\\DISPLAY3".to_owned()),
            ]
        );

        state.select_display(DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned()));
        assert_eq!(
            state.drain_output().events,
            [LauncherOptionsEvent::DisplaySelected(DisplayTarget::Fixed(
                "\\\\.\\DISPLAY2".to_owned()
            ))]
        );

        state.select_display(DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned()));
        assert!(state.drain_output().events.is_empty());

        state.select_display(DisplayTarget::Fixed("\\\\.\\DISPLAY9".to_owned()));
        assert!(state.drain_output().events.is_empty());

        state.select_display(DisplayTarget::Auto);
        assert_eq!(
            state.drain_output().events,
            [LauncherOptionsEvent::DisplaySelected(DisplayTarget::Auto)]
        );
    }

    #[test]
    fn a_saved_screen_that_is_gone_still_opens_on_auto() {

        let state = OptionsDialogState::new(
            labels(),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            display_settings(),
            DisplayTarget::Fixed("\\\\.\\DISPLAY7".to_owned()),
        );
        assert_eq!(state.display_choices().len(), 4);
    }

    #[test]
    fn hd_look_offers_on_only_with_a_pack() {
        assert_eq!(HdLook::choices(), [HdLook::Off, HdLook::On]);
        assert_eq!(HdLook::choices_without_pack(), [HdLook::Off]);
        assert_eq!(HdLook::from_on(true), HdLook::On);
        let values = LauncherOptionsValues::default();
        assert_eq!(values.hd_look, HdLook::Off);
        assert!(!values.hd_look_available);
    }

    #[test]
    fn every_control_is_on_exactly_one_page() {
        let placed: Vec<Setting> = Category::ALL
            .iter()
            .flat_map(|page| page.settings())
            .collect();
        let count = |kind: fn(&Setting) -> bool| placed.iter().filter(|s| kind(s)).count();
        let boxes = LauncherCheckboxId::COUNT
            - 2 * usize::from(!HAS_VSYNC)
            - usize::from(!HAS_HD_MAP_PREVIEWS);
        assert_eq!(count(|s| matches!(s, Setting::Checkbox(_))), boxes);

        assert_eq!(
            count(|s| matches!(s, Setting::Slider(_))),
            LauncherTrackbarId::COUNT - 2
        );
        assert_eq!(
            count(|s| matches!(s, Setting::List(_))),

            10 + usize::from(HAS_GRAPHICS_API) + usize::from(HAS_AUDIO_OUTPUT)
        );
        for (index, setting) in placed.iter().enumerate() {
            assert!(!placed[index + 1..].contains(setting), "{setting:?}");
        }
        for setting in Category::GameControls.settings() {
            assert!(
                setting == Setting::Slider(LauncherTrackbarId::GameSpeed)
                    || placed.contains(&setting),
                "{setting:?}"
            );
        }
    }

    #[test]
    fn zoom_centres_whole_blocks_and_maps_points_both_ways() {

        let wide = ZoomGeometry::new(3440, 1440, 200, FrameShape::Window);
        assert_eq!(
            (wide.src_width, wide.src_height, wide.origin),
            (1720, 720, (0, 0))
        );

        let odd = ZoomGeometry::new(1925, 1083, 300, FrameShape::Window);
        assert_eq!(
            (odd.src_width, odd.src_height, odd.origin),
            (641, 361, (1, 0))
        );
        assert_eq!(odd.source_to_window(10.0, 20.0), (31.0, 60.0));
        assert_eq!(odd.window_to_source(31.0, 60.0), (10.0, 20.0));

        assert_eq!(odd.window_to_source(0.0, 1082.0), (0.0, 360.0));

        let plain = ZoomGeometry::new(800, 600, 100, FrameShape::Window);
        assert_eq!(
            (plain.src_width, plain.src_height, plain.origin),
            (800, 600, (0, 0))
        );
        assert_eq!(plain.window_to_source(399.5, 299.5), (399.5, 299.5));
        assert!(plain.is_whole_window(800, 600));
        assert!(!wide.is_whole_window(3440, 1440));
        assert!(wide.is_sharp() && odd.is_sharp());
    }

    #[test]
    fn a_step_between_whole_zooms_scales_smoothly_from_the_centre() {
        let half = ZoomGeometry::new(1920, 1080, 150, FrameShape::Window);
        assert_eq!(
            (half.src_width, half.src_height, half.origin),
            (1280, 720, (0, 0))
        );
        assert!(!half.is_sharp());
        assert_eq!(half.frame_size(), (1920, 1080));
        assert_eq!(half.source_to_window(10.0, 20.0), (15.0, 30.0));
        assert_eq!(half.window_to_source(15.0, 30.0), (10.0, 20.0));

        let odd = ZoomGeometry::new(1366, 768, 150, FrameShape::Window);
        assert_eq!((odd.src_width, odd.src_height), (910, 512));
        assert_eq!((odd.frame_size(), odd.origin), ((1365, 768), (0, 0)));
        assert!(!odd.is_whole_window(1366, 768));
    }

    #[test]
    fn original_shape_keeps_a_4_3_frame_between_centred_bars() {
        let frame = |w, h, percent| {
            let zoom = ZoomGeometry::new(w, h, percent, FrameShape::Original);
            (zoom.src_width, zoom.src_height, zoom.origin)
        };

        assert_eq!(frame(1920, 1080, 100), (1440, 1080, (240, 0)));
        assert_eq!(frame(1920, 1080, 200), (720, 540, (240, 0)));
        assert_eq!(frame(1920, 1080, 150), (960, 720, (240, 0)));

        assert_eq!(frame(1280, 1024, 100), (1280, 960, (0, 32)));

        assert_eq!(frame(1600, 1200, 200), (800, 600, (0, 0)));
        let whole = ZoomGeometry::new(1024, 768, 100, FrameShape::Original);
        assert!(whole.is_whole_window(1024, 768));
        let barred = ZoomGeometry::new(1920, 1080, 100, FrameShape::Original);
        assert!(!barred.is_whole_window(1920, 1080));

        assert_eq!(barred.window_to_source(100.0, 500.0), (0.0, 500.0));
        assert_eq!(barred.source_to_window(0.0, 0.0), (240.0, 0.0));
    }
}
