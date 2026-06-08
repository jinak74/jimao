use crate::rules::ini_parser::IniSection;
use crate::rules::ini_value::truncate_native_bytes;

const CTOR_RECHARGE_FRAMES: i32 = 4500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SuperWeaponKind {

    MultiMissile,

    IronCurtain,

    LightningStorm,

    ChronoSphere,

    ChronoWarp,

    ParaDrop,

    AmerParaDrop,

    PsychicDominator,

    SpyPlane,

    GeneticConverter,

    ForceShield,

    PsychicReveal,

    GenericWarhead,

    UnitDelivery,

    HunterSeeker,

    Protect,

    Battery,

    SonarPulse,

    EMPulse,

    Firestorm,

    DropPod,

    IonCannon,

    NoEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AresSuperWeaponFlags(u16);

impl AresSuperWeaponFlags {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const NO_ANIM: Self = Self(0x1);
    pub(crate) const NO_SOUND: Self = Self(0x2);
    pub(crate) const NO_EVENT: Self = Self(0x4);
    pub(crate) const NO_EVA: Self = Self(0x8);
    pub(crate) const NO_MONEY: Self = Self(0x10);
    pub(crate) const NO_CLEANUP: Self = Self(0x20);
    pub(crate) const NO_MESSAGE: Self = Self(0x40);
    pub(crate) const PRE_CLICK: Self = Self(0x80);
    pub(crate) const POST_CLICK: Self = Self(0x100);

    const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) const fn has(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }
}

impl SuperWeaponKind {

    pub const fn ares_handler_kind(self) -> Self {
        match self {
            Self::IronCurtain => Self::Protect,
            other => other,
        }
    }

    pub(crate) const fn has_ares_handler(self) -> bool {
        self.is_extension() || self.is_ares_redirect()
    }

    pub(crate) const fn is_ares_redirect(self) -> bool {
        matches!(
            self,
            Self::IronCurtain
                | Self::ChronoSphere
                | Self::ChronoWarp
                | Self::MultiMissile
                | Self::GeneticConverter
                | Self::PsychicDominator
                | Self::PsychicReveal
                | Self::SpyPlane
                | Self::LightningStorm
                | Self::ParaDrop
                | Self::AmerParaDrop
        )
    }

    pub(crate) const fn ares_flags(self) -> AresSuperWeaponFlags {
        use AresSuperWeaponFlags as F;
        match self {
            Self::ChronoSphere => F::NO_ANIM
                .with(F::NO_EVA)
                .with(F::NO_MONEY)
                .with(F::NO_EVENT)
                .with(F::NO_CLEANUP)
                .with(F::NO_MESSAGE)
                .with(F::PRE_CLICK),
            Self::ChronoWarp => F::NO_ANIM.with(F::NO_EVENT).with(F::POST_CLICK),
            Self::MultiMissile | Self::PsychicDominator => F::NO_EVENT,
            Self::LightningStorm => F::NO_MESSAGE.with(F::NO_EVENT),
            _ => F::NONE,
        }
    }

    pub const fn is_extension(self) -> bool {
        matches!(
            self,
            Self::GenericWarhead
                | Self::UnitDelivery
                | Self::HunterSeeker
                | Self::Protect
                | Self::Battery
                | Self::SonarPulse
                | Self::EMPulse
                | Self::Firestorm
                | Self::DropPod
        )
    }

    pub const fn native_index(self) -> i32 {
        match self {
            Self::MultiMissile => 0,
            Self::IronCurtain => 1,
            Self::LightningStorm => 2,
            Self::ChronoSphere => 3,
            Self::ChronoWarp => 4,
            Self::ParaDrop => 5,
            Self::AmerParaDrop => 6,
            Self::PsychicDominator => 7,
            Self::SpyPlane => 8,
            Self::GeneticConverter => 9,
            Self::ForceShield => 10,
            Self::PsychicReveal => 11,
            Self::UnitDelivery => 0x101,
            Self::HunterSeeker => 0x102,
            Self::Protect => 0x103,
            Self::Battery => 0x104,
            Self::SonarPulse => 0x105,
            Self::EMPulse => 0x106,
            Self::Firestorm => 0x107,
            Self::DropPod => 0x108,

            Self::IonCannon => 0x201,
            Self::GenericWarhead => -1,
            Self::NoEffect => -1,
        }
    }

    pub fn from_ini_str(s: &str) -> Option<Self> {
        let ares = crate::rules::ares_switch::ares_way();
        match s.to_ascii_lowercase().as_str() {
            "multimissile" => Some(Self::MultiMissile),
            "ironcurtain" => Some(Self::IronCurtain),
            "lightningstorm" => Some(Self::LightningStorm),
            "chronosphere" => Some(Self::ChronoSphere),
            "chronowarp" => Some(Self::ChronoWarp),
            "paradrop" => Some(Self::ParaDrop),
            "amerparadrop" => Some(Self::AmerParaDrop),
            "psychicdominator" => Some(Self::PsychicDominator),
            "spyplane" => Some(Self::SpyPlane),
            "geneticconverter" => Some(Self::GeneticConverter),
            "forceshield" => Some(Self::ForceShield),
            "psychicreveal" => Some(Self::PsychicReveal),
            "unitdelivery" if ares => Some(Self::UnitDelivery),
            "hunterseeker" if ares => Some(Self::HunterSeeker),
            "genericwarhead" if ares => Some(Self::GenericWarhead),
            "protect" if ares => Some(Self::Protect),
            "battery" if ares => Some(Self::Battery),
            "sonarpulse" if ares => Some(Self::SonarPulse),
            "empulse" if ares => Some(Self::EMPulse),

            "firestorm" if ares => Some(Self::Firestorm),

            "droppod" if ares => Some(Self::DropPod),

            "ioncannon" => Some(Self::IonCannon),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GenericWarheadSettings {

    pub warhead: Option<String>,
    pub damage: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperWeaponPresentation {
    pub(crate) animation: Option<Option<String>>,
    pub(crate) height: i32,
    pub(crate) visibility: crate::rules::superweapon_targeting::HouseMask,
    pub(crate) sound: Option<Option<String>>,

    #[serde(default)]
    pub(crate) activation_sound: Option<Option<String>>,
    #[serde(default)]
    pub(crate) messages: AresSuperWeaponMessages,
    #[serde(default)]
    pub(crate) eva: AresSuperWeaponEva,
    #[serde(default)]
    pub(crate) texts: AresSuperWeaponTexts,

    #[serde(default = "all_houses")]
    pub(crate) timer_visibility: crate::rules::superweapon_targeting::HouseMask,
}

fn all_houses() -> crate::rules::superweapon_targeting::HouseMask {
    crate::rules::superweapon_targeting::HouseMask::ALL
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresSuperWeaponEva {
    ready: Option<String>,
    activated: Option<String>,
    detected: Option<String>,
}

impl AresSuperWeaponEva {
    pub fn ready(&self) -> Option<&str> {
        self.ready.as_deref()
    }
    pub fn activated(&self) -> Option<&str> {
        self.activated.as_deref()
    }
    pub fn detected(&self) -> Option<&str> {
        self.detected.as_deref()
    }

    pub(crate) fn initialize_for_kind(
        &mut self,
        kind: Option<&str>,
        eva: &crate::rules::sound_ini::EvaRegistry,
    ) {

        let names = match kind {
            Some(kind) if kind.eq_ignore_ascii_case("ChronoSphere") => [
                "EVA_ChronosphereReady",
                "EVA_ChronosphereActivated",
                "EVA_ChronosphereDetected",
            ],

            Some(kind) if kind.eq_ignore_ascii_case("PsychicDominator") => [
                "EVA_PsychicDominatorReady",
                "EVA_PsychicDominatorActivated",
                "EVA_PsychicDominatorDetected",
            ],

            Some(kind) if kind.eq_ignore_ascii_case("GeneticConverter") => [
                "EVA_GeneticMutatorReady",
                "EVA_GeneticMutatorActivated",
                "EVA_GeneticMutatorDetected",
            ],

            Some(kind) if kind.eq_ignore_ascii_case("LightningStorm") => [
                "EVA_LightningStormReady",
                "EVA_LightningStormCreated",
                "EVA_WeatherDeviceReady",
            ],

            Some(kind) if kind.eq_ignore_ascii_case("MultiMissile") => [
                "EVA_NuclearMissileReady",
                "EVA_NuclearMissileLaunched",
                "EVA_NuclearSiloDetected",
            ],
            Some(kind) if kind.eq_ignore_ascii_case("HunterSeeker") => [
                "EVA_HunterSeekerReady",
                "EVA_HunterSeekerLaunched",
                "EVA_HunterSeekerDetected",
            ],
            Some(kind) if kind.eq_ignore_ascii_case("Protect") => [
                "EVA_IronCurtainReady",
                "EVA_IronCurtainActivated",
                "EVA_IronCurtainDetected",
            ],

            Some(kind) if kind.eq_ignore_ascii_case("DropPod") => [
                "EVA_DropPodReady",
                "EVA_DropPodActivated",
                "EVA_DropPodDetected",
            ],

            Some(kind) if kind.eq_ignore_ascii_case("PsychicReveal") => {
                self.ready = eva
                    .entry("EVA_PsychicRevealReady")
                    .map(|entry| entry.name.clone());
                return;
            }

            Some(kind)
                if kind.eq_ignore_ascii_case("SpyPlane")
                    || kind.eq_ignore_ascii_case("ParaDrop")
                    || kind.eq_ignore_ascii_case("AmerParaDrop") =>
            {
                let ready = if kind.eq_ignore_ascii_case("SpyPlane") {
                    "EVA_SpyPlaneReady"
                } else {
                    "EVA_ReinforcementsReady"
                };
                self.ready = eva.entry(ready).map(|entry| entry.name.clone());
                return;
            }
            _ => return,
        };
        let find = |name| eva.entry(name).map(|entry| entry.name.clone());
        self.ready = find(names[0]);
        self.activated = find(names[1]);
        self.detected = find(names[2]);
    }

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        eva: &crate::rules::sound_ini::EvaRegistry,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();

        self.ready = eva.read_rules_reference(
            Some(section),
            "EVA.Ready",
            self.ready.as_deref().unwrap_or(""),
        );
        self.activated = eva.read_rules_reference(
            Some(section),
            "EVA.Activated",
            self.activated.as_deref().unwrap_or(""),
        );
        self.detected = eva.read_rules_reference(
            Some(section),
            "EVA.Detected",
            self.detected.as_deref().unwrap_or(""),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum AresSuperWeaponMessage {

    Detected,

    Ready,

    Launch,

    Activate,

    Abort,

    InsufficientFunds,

    CannotFire,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresSuperWeaponMessages {
    cannot_fire: String,
    insufficient_funds: String,
    firer_color: bool,
    color_scheme: i32,
    #[serde(default)]
    detected: String,
    #[serde(default)]
    ready: String,
    #[serde(default)]
    launch: String,
    #[serde(default)]
    activate: String,
    #[serde(default)]
    abort: String,
}

impl Default for AresSuperWeaponMessages {
    fn default() -> Self {

        Self {
            cannot_fire: String::new(),
            insufficient_funds: String::new(),
            firer_color: false,
            color_scheme: -1,
            detected: String::new(),
            ready: String::new(),
            launch: String::new(),
            activate: String::new(),
            abort: String::new(),
        }
    }
}

impl AresSuperWeaponMessages {
    pub fn cannot_fire(&self) -> &str {
        &self.cannot_fire
    }
    pub fn insufficient_funds(&self) -> &str {
        &self.insufficient_funds
    }
    pub fn firer_color(&self) -> bool {
        self.firer_color
    }
    pub fn color_scheme(&self) -> i32 {
        self.color_scheme
    }

    pub(crate) fn initialize_for_kind(&mut self, kind: Option<&str>) {
        let is = |name: &str| kind.is_some_and(|kind| kind.eq_ignore_ascii_case(name));
        if is("PsychicDominator") {
            self.abort = "Msg:DominatorActive".to_owned();
        } else if is("LightningStorm") {
            self.launch = "TXT_LIGHTNING_STORM_APPROACHING".to_owned();
            self.activate = "TXT_LIGHTNING_STORM".to_owned();
            self.abort = "Msg:LightningStormActive".to_owned();
        }
    }

    pub fn label(&self, message: AresSuperWeaponMessage) -> &str {
        match message {
            AresSuperWeaponMessage::Detected => &self.detected,
            AresSuperWeaponMessage::Ready => &self.ready,
            AresSuperWeaponMessage::Launch => &self.launch,
            AresSuperWeaponMessage::Activate => &self.activate,
            AresSuperWeaponMessage::Abort => &self.abort,
            AresSuperWeaponMessage::InsufficientFunds => &self.insufficient_funds,
            AresSuperWeaponMessage::CannotFire => &self.cannot_fire,
        }
    }

    fn read_pass(&mut self, section: &IniSection, color_scheme: i32) {
        let _ares = crate::rules::ares_switch::ares_reads();

        self.firer_color = section.read_ares_bool("Message.FirerColor", self.firer_color);
        self.color_scheme = color_scheme;
        for (key, label) in [
            ("Message.Detected", &mut self.detected),
            ("Message.Ready", &mut self.ready),
            ("Message.Launch", &mut self.launch),
            ("Message.Activate", &mut self.activate),
            ("Message.Abort", &mut self.abort),
            ("Message.InsufficientFunds", &mut self.insufficient_funds),
            ("Message.CannotFire", &mut self.cannot_fire),
        ] {
            *label = section.read_ares_csf_label(key, label);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresSuperWeaponTexts {
    preparing: String,
    hold: String,
    ready: String,
    charging: String,
    active: String,
}

impl Default for AresSuperWeaponTexts {
    fn default() -> Self {

        Self {
            preparing: String::new(),
            hold: "TXT_HOLD".to_owned(),
            ready: "TXT_READY".to_owned(),
            charging: "TXT_CHARGING".to_owned(),
            active: "TXT_FIRESTORM_ON".to_owned(),
        }
    }
}

impl AresSuperWeaponTexts {
    pub fn preparing(&self) -> &str {
        &self.preparing
    }
    pub fn hold(&self) -> &str {
        &self.hold
    }
    pub fn ready(&self) -> &str {
        &self.ready
    }
    pub fn charging(&self) -> &str {
        &self.charging
    }
    pub fn active(&self) -> &str {
        &self.active
    }

    pub(crate) fn initialize_for_kind(&mut self, kind: Option<&str>) {
        if kind.is_some_and(|kind| kind.eq_ignore_ascii_case("HunterSeeker")) {
            self.ready = "TXT_RELEASE".to_owned();
        }
    }

    fn read_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        for (key, label) in [
            ("Text.Preparing", &mut self.preparing),
            ("Text.Ready", &mut self.ready),
            ("Text.Hold", &mut self.hold),
            ("Text.Charging", &mut self.charging),
            ("Text.Active", &mut self.active),
        ] {
            *label = section.read_ares_csf_label(key, label);
        }
    }
}

impl Default for AresSuperWeaponPresentation {
    fn default() -> Self {

        Self {
            animation: None,
            height: 0,
            visibility: crate::rules::superweapon_targeting::HouseMask::ALL,
            sound: None,
            activation_sound: None,
            messages: AresSuperWeaponMessages::default(),
            eva: AresSuperWeaponEva::default(),
            texts: AresSuperWeaponTexts::default(),
            timer_visibility: crate::rules::superweapon_targeting::HouseMask::ALL,
        }
    }
}

impl AresSuperWeaponPresentation {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        animation: Option<Option<String>>,
        message_color: i32,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();

        if let Some(mask) =
            crate::rules::superweapon_targeting::HouseMask::read_ares(section, "SW.TimerVisibility")
        {
            self.timer_visibility = mask;
        }
        if let Some(animation) = animation {
            self.animation = Some(animation);
        }
        self.height = section.read_ares_int("SW.AnimationHeight", self.height);
        if let Some(mask) = crate::rules::superweapon_targeting::HouseMask::read_ares(
            section,
            "SW.AnimationVisibility",
        ) {
            self.visibility = mask;
        }
        self.messages.read_pass(section, message_color);
        self.texts.read_pass(section);
    }
}

#[derive(Debug, Clone)]
pub struct SuperWeaponType {
    pub(crate) presentation: AresSuperWeaponPresentation,

    pub id: String,

    pub ui_name: Option<String>,

    pub kind: SuperWeaponKind,

    pub range: f32,

    pub line_multiplier: i32,

    pub recharge_time_frames: i32,

    pub is_powered: bool,

    pub action: Option<String>,

    pub sidebar_image: Option<String>,

    sidebar_pcx: Option<String>,

    sidebar_palette: Option<String>,

    pub show_timer: bool,

    pub disableable_from_shell: bool,

    pub use_charge_drain: bool,

    pub pre_click: bool,

    pub post_click: bool,

    pub pre_dependent: i32,

    pub weapon_type: Option<String>,

    pub aux_building: Option<String>,

    pub unit_delivery: Option<UnitDeliveryRules>,

    pub building_requirements: Option<SuperWeaponBuildingRequirements>,

    pub money_amount: i32,

    pub insufficient_funds_eva: Option<String>,

    pub impatient_eva: Option<String>,

    pub select_target_eva: Option<String>,

    pub special_sound: Option<String>,

    pub start_sound: Option<String>,

    pub flash_sidebar_tab_frames: i32,

    pub ai_defend_against: bool,

    pub manual_control: bool,

    pub sw_show_cameo: bool,

    #[cfg(feature = "phobos")]
    pub sw_sidebar_allow: Option<bool>,

    #[cfg(feature = "phobos")]
    pub sw_sidebar_priority_houses: Vec<String>,

    #[cfg(feature = "phobos")]
    pub sw_sidebar_required_houses: Option<Vec<String>>,

    #[cfg(feature = "phobos")]
    pub sw_sidebar_significance: i32,

    pub generic_warhead: Option<GenericWarheadSettings>,

    pub hunter_seeker: Option<crate::rules::hunter_seeker::HunterSeekerSettings>,
}

fn read_ares_sw_range(section: &IniSection) -> Option<(f32, i32)> {
    let tokens = section.read_list("SW.Range", 0x800)?;
    let width = crate::rules::ini_value::parse_leading_f64(tokens.first()?) as f32;
    let height = tokens
        .get(1)
        .map_or(0, |token| crate::rules::ini_value::crt_atoi(token));
    Some((width, height))
}

fn sw_range_or_radius(range: (f32, i32), default_radius: i32) -> (f32, i32) {
    if range.0 < 0.0 && range.1 < 0 {
        (default_radius as f32, -1)
    } else {
        range
    }
}

impl SuperWeaponType {

    pub fn has_action(&self, action: &str) -> bool {
        self.action
            .as_deref()
            .unwrap_or("None")
            .eq_ignore_ascii_case(action)
    }

    pub fn ares_messages(&self) -> &AresSuperWeaponMessages {
        &self.presentation.messages
    }

    pub fn ares_texts(&self) -> &AresSuperWeaponTexts {
        &self.presentation.texts
    }

    pub fn ares_eva(&self) -> Option<&AresSuperWeaponEva> {
        self.kind
            .has_ares_handler()
            .then_some(&self.presentation.eva)
    }

    pub fn sidebar_pcx(&self) -> Option<&str> {
        self.sidebar_pcx.as_deref()
    }

    pub fn sidebar_palette(&self) -> Option<&str> {
        self.sidebar_palette.as_deref()
    }

    pub fn from_ini_section(id: &str, section: &IniSection) -> Self {

        Self::from_ini_section_with_range(id, section, None, 3)
    }

    pub(crate) fn from_ini_section_with_range(
        id: &str,
        section: &IniSection,
        processed_range: Option<(f32, i32)>,
        psychic_reveal_radius: i32,
    ) -> Self {
        let ares_way = crate::rules::ares_switch::ares_way();

        let range = section.read_float("Range", 0.0);
        let line_multiplier = section.read_int("LineMultiplier", 0);

        let kind = section
            .read_string_with("Type", 0x28, None, |current, value| {
                SuperWeaponKind::from_ini_str(value).or(current)
            })

            .unwrap_or(SuperWeaponKind::NoEffect);
        let (extension_kind, ares_click_flags) = if ares_way {
            (
                kind.has_ares_handler(),
                (
                    kind.ares_flags().has(AresSuperWeaponFlags::PRE_CLICK),
                    kind.ares_flags().has(AresSuperWeaponFlags::POST_CLICK),
                ),
            )
        } else {
            (false, (false, false))
        };
        Self {
            presentation: AresSuperWeaponPresentation::default(),
            id: id.to_string(),

            ui_name: section.read_name("UIName", 0x20).map(str::to_string),
            kind,
            range,
            line_multiplier,

            recharge_time_frames: section.read_double_with(
                "RechargeTime",
                CTOR_RECHARGE_FRAMES,
                |frames, minutes| {
                    if minutes == 0.0 {
                        frames
                    } else {
                        (minutes * 900.0) as i32
                    }
                },
            ),
            is_powered: section.read_bool("IsPowered", true),

            action: match kind.ares_handler_kind() {

                SuperWeaponKind::IonCannon => section
                    .read_action_name_with("Action", Some("IonCannon"))
                    .map(str::to_string),
                _ if !ares_way => section.read_action_name("Action").map(str::to_string),
                SuperWeaponKind::GenericWarhead => Some("Attack".to_string()),

                SuperWeaponKind::HunterSeeker => None,

                SuperWeaponKind::Battery => None,

                SuperWeaponKind::Firestorm => None,

                SuperWeaponKind::Protect => Some("IronCurtain".to_string()),

                SuperWeaponKind::SonarPulse | SuperWeaponKind::PsychicReveal => {
                    let range = processed_range
                        .or_else(|| {
                            crate::rules::ares_switch::ares_read(|| read_ares_sw_range(section))
                        })
                        .unwrap_or((-1.0, -1));
                    let (cursor, fallback) = if kind == SuperWeaponKind::SonarPulse {
                        ("Attack", 10)
                    } else {
                        ("PsychicReveal", psychic_reveal_radius.min(10))
                    };
                    (!(sw_range_or_radius(range, fallback).0 < 0.0)).then(|| cursor.to_owned())
                }

                SuperWeaponKind::EMPulse => (!section.read_ares_bool("EMPulse.TargetSelf", false))
                    .then(|| "Attack".to_string()),

                SuperWeaponKind::DropPod => Some("ParaDrop".to_string()),
                SuperWeaponKind::UnitDelivery => Some(
                    section
                        .read_name("Action", 0x20)
                        .filter(|action| !action.eq_ignore_ascii_case("Custom"))
                        .unwrap_or("ParaDrop")
                        .to_string(),
                ),

                SuperWeaponKind::ChronoSphere => Some("ChronoSphere".to_string()),
                SuperWeaponKind::ChronoWarp => Some("ChronoWarp".to_string()),

                SuperWeaponKind::MultiMissile => Some("Nuke".to_string()),

                SuperWeaponKind::GeneticConverter => Some("GeneticConverter".to_string()),

                SuperWeaponKind::PsychicDominator => Some("PsychicDominator".to_string()),

                SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop => {
                    Some("ParaDrop".to_string())
                }

                SuperWeaponKind::SpyPlane => Some("SpyPlane".to_string()),

                SuperWeaponKind::LightningStorm => Some("LightningStorm".to_string()),
                _ => section.read_action_name("Action").map(str::to_string),
            },

            sidebar_image: section
                .read_name("SidebarImage", 0x100)
                .map(|name| truncate_native_bytes(name, 0x18).to_string()),

            sidebar_pcx: section.read_ares_pcx_filename("SidebarPCX"),
            sidebar_palette: crate::rules::ares_switch::ares_read(|| {
                section.read_name("SidebarPalette", 2048).map(str::to_owned)
            }),
            show_timer: section.read_bool("ShowTimer", false),
            disableable_from_shell: section.read_bool("DisableableFromShell", false),

            use_charge_drain: {
                let forced = ares_way
                    && matches!(kind, SuperWeaponKind::Battery | SuperWeaponKind::Firestorm);
                forced || section.read_bool("UseChargeDrain", false)
            },

            pre_click: if extension_kind {
                ares_click_flags.0
            } else {
                section.read_bool("PreClick", false)
            },
            post_click: if extension_kind {
                ares_click_flags.1
            } else {
                section.read_bool("PostClick", false)
            },

            pre_dependent: if extension_kind {
                -1
            } else {
                section.read_string_with("PreDependent", 0x28, -1, |current, value| {
                    SuperWeaponKind::from_ini_str(value)
                        .filter(|kind| (0..12).contains(&kind.native_index()))
                        .map_or(current, SuperWeaponKind::native_index)
                })
            },

            weapon_type: None,
            aux_building: None,
            building_requirements: None,
            money_amount: if ares_way {
                section.read_ares_int("Money.Amount", 0)
            } else {
                0
            },
            insufficient_funds_eva: None,
            impatient_eva: None,
            select_target_eva: Some("EVA_SelectTarget".to_owned()),
            unit_delivery: None,
            hunter_seeker: None,
            special_sound: section.read_name("SpecialSound", 0x80).map(str::to_string),
            start_sound: section.read_name("StartSound", 0x80).map(str::to_string),

            flash_sidebar_tab_frames: section.read_int("FlashSidebarTabFrames", -1),
            ai_defend_against: section.read_bool("AIDefendAgainst", false),
            manual_control: section.read_bool("ManualControl", false),
            sw_show_cameo: section.read_bool("SW.ShowCameo", true),
            #[cfg(feature = "phobos")]
            sw_sidebar_allow: section.read_bool_value("SuperWeaponSidebar.Allow"),

            #[cfg(feature = "phobos")]
            sw_sidebar_priority_houses: section
                .read_list("SuperWeaponSidebar.PriorityHouses", 0x80)
                .unwrap_or_default()
                .into_iter()
                .map(str::to_string)
                .collect(),
            #[cfg(feature = "phobos")]
            sw_sidebar_required_houses: section
                .read_list("SuperWeaponSidebar.RequiredHouses", 0x80)
                .map(|tokens| tokens.into_iter().map(str::to_string).collect()),
            #[cfg(feature = "phobos")]
            sw_sidebar_significance: section.read_int("SuperWeaponSidebar.Significance", 0),
            generic_warhead: (ares_way && kind == SuperWeaponKind::GenericWarhead).then(|| {
                GenericWarheadSettings {
                    warhead: None,
                    damage: crate::rules::ares_switch::ares_read(|| {
                        section.read_int("SW.Damage", 0)
                    }),
                }
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TechnoTypeReference {
    pub category: crate::rules::object_type::ObjectCategory,
    pub id: String,
}

pub type DeliveryType = TechnoTypeReference;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum DeliveryOwner {
    #[default]
    Invoker,
    Neutral,
    Special,
    Civilian,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct UnitDeliveryRules {
    pub types: Vec<DeliveryType>,
    pub owner: DeliveryOwner,
    pub base_normal: bool,
    pub activation_sound: Option<String>,
}

impl Default for UnitDeliveryRules {
    fn default() -> Self {
        Self {
            types: Vec::new(),
            owner: DeliveryOwner::Invoker,
            base_normal: true,
            activation_sound: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SuperWeaponBuildingRequirements {
    pub auxiliary: Vec<String>,
    pub negative: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperWeaponAvailability {
    allow_player: bool,
    allow_ai: bool,
    required_houses: u32,
    forbidden_houses: u32,
    shots: i32,

    #[serde(default)]
    always_granted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct AresSuperWeaponMetadata {
    availability: AresSuperWeaponAvailability,
    native_auxiliary: Option<String>,
    buildings: Option<SuperWeaponBuildingRequirements>,
    charge: AresSuperWeaponCharge,
    influence: crate::rules::superweapon_influence::SuperWeaponInfluence,
    targeting: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    launch: AresSuperWeaponLaunch,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperWeaponCharge {
    pub(crate) initial_ready: bool,
    pub(crate) virtual_charge: bool,
    #[serde(default)]
    charge_to_drain_ratio: Option<crate::util::native_x87::NativeF64Bits>,
    #[serde(default)]
    money_drain_amount: i32,
    #[serde(default)]
    money_drain_delay: i32,
    #[serde(default)]
    unstoppable: bool,
}

impl AresSuperWeaponCharge {

    pub(super) fn read_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.unstoppable = section.read_ares_bool("SW.Unstoppable", self.unstoppable);
        self.money_drain_amount =
            section.read_ares_int("Money.DrainAmount", self.money_drain_amount);
        self.money_drain_delay = section.read_ares_int("Money.DrainDelay", self.money_drain_delay);
        self.charge_to_drain_ratio = section
            .read_ares_nullable_double_bits("SW.ChargeToDrainRatio", self.charge_to_drain_ratio);
        self.initial_ready = section.read_ares_bool("SW.InitialReady", self.initial_ready);
        self.virtual_charge = section.read_ares_bool("SW.VirtualCharge", self.virtual_charge);
    }

    pub(crate) fn charge_to_drain_ratio(
        &self,
        rules_ratio: crate::util::native_x87::NativeF64Bits,
    ) -> crate::util::native_x87::NativeF64Bits {
        self.charge_to_drain_ratio.unwrap_or(rules_ratio)
    }

    pub(crate) fn money_drain(&self) -> (i32, i32) {
        (self.money_drain_amount, self.money_drain_delay)
    }

    pub(crate) fn unstoppable(&self) -> bool {
        self.unstoppable
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperWeaponLaunch {
    radar_event: bool,
    group: i32,

    range: (u32, i32),

    protect_duration: Option<i32>,
    protect_power_outage: Option<i32>,
    protect_fade_sound_time: Option<i32>,

    sonar_delay: i32,

    battery_power: i32,
    battery_keep_online: Vec<String>,
    battery_overpower: Vec<String>,

    #[serde(default)]
    post_dependent: String,

    #[serde(default)]
    chronosphere: AresChronosphereRules,

    #[serde(default)]
    warhead: Option<Option<String>>,
    #[serde(default)]
    damage: Option<i32>,

    #[serde(default)]
    nuke: AresNukeRules,

    #[serde(default)]
    lighting: AresSuperWeaponLighting,

    #[serde(default)]
    mutate: AresMutateRules,

    #[serde(default)]
    deferment: Option<i32>,

    #[serde(default)]
    dominator: AresDominatorRules,

    #[serde(default)]
    spy_plane: AresSpyPlaneRules,

    #[serde(default)]
    lightning: AresLightningRules,

    #[serde(default)]
    emp_pulse: AresEMPulseRules,

    #[serde(default)]
    drop_pod: AresDropPodRules,

    #[serde(default)]
    paradrop: AresParaDropRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresDropPodRules {
    pub(crate) minimum: Option<i32>,
    pub(crate) maximum: Option<i32>,
    pub(crate) veterancy: crate::util::native_x87::NativeF64Bits,
    pub(crate) types: Vec<TechnoTypeReference>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresParaDropPlane {
    pub(crate) aircraft: Option<String>,
    pub(crate) types: Vec<TechnoTypeReference>,
    pub(crate) counts: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum AresParaDropOwner {

    Default,

    Side(i32),

    Country(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresParaDropRules {
    lists: Vec<(AresParaDropOwner, Vec<AresParaDropPlane>)>,
}

impl AresParaDropPlane {

    fn read(
        &mut self,
        section: &IniSection,
        base: &str,
        index: usize,
        aircraft: &impl Fn(&str) -> Option<Option<String>>,
        types: &impl Fn(&str) -> Option<Vec<TechnoTypeReference>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        use crate::rules::object_type::ObjectCategory;
        let base = if index == 0 {
            base.to_owned()
        } else {
            format!("{base}.Plane{}", index + 1)
        };
        if let Some(plane) = aircraft(&format!("{base}.Aircraft")) {
            self.aircraft = plane;
        }
        let Some(read) = types(&format!("{base}.Types")) else {
            return;
        };
        self.types = read
            .into_iter()
            .filter(|ty| {
                matches!(
                    ty.category,
                    ObjectCategory::Infantry | ObjectCategory::Vehicle
                )
            })
            .collect();
        match section.read_ares_int_list(&format!("{base}.Num")) {
            Some(counts) if counts.len() == self.types.len() => self.counts = counts,
            _ => {
                self.types.clear();
                self.counts.clear();
            }
        }
    }
}

const PARADROP_PLANE_LIMIT: i32 = 1024;

impl AresParaDropRules {

    pub(crate) fn planes(&self, owner: &AresParaDropOwner) -> Option<&[AresParaDropPlane]> {
        self.lists
            .iter()
            .find(|(key, _)| match (key, owner) {
                (AresParaDropOwner::Country(key), AresParaDropOwner::Country(owner)) => {
                    key.eq_ignore_ascii_case(owner)
                }
                _ => key == owner,
            })
            .map(|(_, planes)| planes.as_slice())
    }

    fn try_emplace(&mut self, owner: AresParaDropOwner) -> (&mut Vec<AresParaDropPlane>, bool) {
        match self.lists.iter().position(|(key, _)| *key == owner) {
            Some(index) => (&mut self.lists[index].1, false),
            None => {
                self.lists.push((owner, Vec::new()));
                (&mut self.lists.last_mut().expect("just pushed").1, true)
            }
        }
    }

    pub(crate) fn initialize_american(
        &mut self,
        types: Vec<TechnoTypeReference>,
        counts: Vec<i32>,
    ) {
        self.try_emplace(AresParaDropOwner::Default)
            .0
            .push(AresParaDropPlane {
                aircraft: None,
                types,
                counts,
            });
    }

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        sides: &[String],
        countries: &[(String, i32)],
        aircraft: impl Fn(&str) -> Option<Option<String>>,
        types: impl Fn(&str) -> Option<Vec<TechnoTypeReference>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let mut read = |owner, base: &str, new_count: usize| {
            let (planes, inserted) = self.try_emplace(owner);
            let current = if inserted { new_count } else { planes.len() };
            let current = i32::try_from(current).unwrap_or(PARADROP_PLANE_LIMIT);
            let count = section
                .read_int(&format!("{base}.Count"), current)
                .clamp(0, PARADROP_PLANE_LIMIT);
            planes.resize(count as usize, AresParaDropPlane::default());
            for (index, plane) in planes.iter_mut().enumerate() {
                plane.read(section, base, index, &aircraft, &types);
            }
            planes.len()
        };
        let default_count = read(AresParaDropOwner::Default, "ParaDrop", 1);
        let mut side_counts = Vec::with_capacity(sides.len());
        for (index, side) in sides.iter().enumerate() {
            side_counts.push(read(
                AresParaDropOwner::Side(index as i32),
                &format!("ParaDrop.{side}"),
                default_count,
            ));
        }
        for (country, side) in countries {

            let count = usize::try_from(*side)
                .ok()
                .and_then(|side| side_counts.get(side).copied())
                .unwrap_or(0);
            read(
                AresParaDropOwner::Country(country.clone()),
                &format!("ParaDrop.{country}"),
                count,
            );
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresDropPodGlobalRules {
    pub(crate) trailer: Option<Option<String>>,
    pub(crate) types: Vec<TechnoTypeReference>,
    pub(crate) minimum: i32,
    pub(crate) maximum: i32,

    #[serde(default)]
    pub(crate) locomotor: DropPodLocomotorRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct DropPodLocomotorRules {
    pub(crate) anims: Vec<String>,
    pub(crate) weapon: Option<String>,
    pub(crate) height: i32,
    pub(crate) speed: i32,
    pub(crate) angle: crate::util::native_x87::NativeF64Bits,
    pub(crate) puff: Option<String>,
    pub(crate) atmosphere_entry: Option<String>,
}

impl Default for DropPodLocomotorRules {

    fn default() -> Self {
        Self {
            anims: Vec::new(),
            weapon: None,
            height: 1500,
            speed: 40,
            angle: crate::util::native_x87::NativeF64Bits::from_bits(0x3FF9_21FB_5444_2D18),
            puff: None,
            atmosphere_entry: None,
        }
    }
}

impl DropPodLocomotorRules {

    const ANGLE_MAX: f64 = 1.1780972450961724;
    const ANGLE_MIN: f64 = 0.39269908169872414;

    pub(crate) fn read_general(&mut self, general: &IniSection) {
        self.height = general.read_int("DropPodHeight", self.height);
        self.speed = general.read_int("DropPodSpeed", self.speed);
        let mut angle = f64::from_bits(general.read_double_bits("DropPodAngle", self.angle).bits());
        if Self::ANGLE_MAX <= angle {
            angle = Self::ANGLE_MAX;
        }
        if angle <= Self::ANGLE_MIN {
            angle = Self::ANGLE_MIN;
        }
        self.angle = crate::util::native_x87::NativeF64Bits::from_bits(angle.to_bits());
    }

    pub(crate) fn read_anims(&mut self, resolved: Option<Vec<String>>) {
        if let Some(anims) = resolved {
            self.anims = anims;
        }
    }

    pub(crate) fn read_weapon(&mut self, resolved: Option<Option<String>>) {
        if let Some(weapon) = resolved {
            self.weapon = weapon;
        }
    }

    pub(crate) fn read_audio_visual(&mut self, key: &str, resolved: Option<Option<String>>) {
        let Some(resolved) = resolved else {
            return;
        };
        match key {
            "DropPodPuff" => self.puff = resolved,
            "AtmosphereEntry" => self.atmosphere_entry = resolved,
            _ => {}
        }
    }
}

impl AresDropPodGlobalRules {

    pub(crate) fn read_pass(
        &mut self,
        general: Option<&IniSection>,
        trailer: Option<Option<String>>,
        types: Option<Vec<TechnoTypeReference>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if trailer.is_some() {
            self.trailer = trailer;
        }
        if let Some(types) = types {
            self.types = types;
        }
        if let Some(general) = general {
            self.minimum = general.read_ares_int("DropPodMinimum", self.minimum);
            self.maximum = general.read_ares_int("DropPodMaximum", self.maximum);
        }
    }
}

impl Default for AresDropPodRules {
    fn default() -> Self {
        Self {
            minimum: None,
            maximum: None,
            veterancy: crate::util::native_x87::NativeF64Bits::from_bits(2.0_f64.to_bits()),
            types: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresEMPulseRules {
    pub(crate) linked: bool,
    pub(crate) target_self: bool,
    pub(crate) pulse_delay: i32,
    pub(crate) pulse_ball: Option<Option<String>>,
    pub(crate) cannons: Vec<String>,
    pub(crate) max_count: i32,
}

impl Default for AresEMPulseRules {
    fn default() -> Self {
        Self {
            linked: false,
            target_self: false,
            pulse_delay: 32,
            pulse_ball: None,
            cannons: Vec::new(),
            max_count: -1,
        }
    }
}

impl AresEMPulseRules {

    fn read_pass(
        &mut self,
        section: &IniSection,
        pulse_ball: Option<Option<String>>,
        cannons: Option<Vec<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.max_count = section.read_ares_int("SW.MaxCount", self.max_count);
        self.linked = section.read_ares_bool("EMPulse.Linked", self.linked);
        self.target_self = section.read_ares_bool("EMPulse.TargetSelf", self.target_self);
        self.pulse_delay = section.read_ares_int("EMPulse.PulseDelay", self.pulse_delay);
        if pulse_ball.is_some() {
            self.pulse_ball = pulse_ball;
        }
        if let Some(cannons) = cannons {
            self.cannons = cannons;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresLightningRules {

    pub(crate) duration: Option<i32>,

    pub(crate) hit_delay: Option<i32>,

    pub(crate) scatter_delay: Option<i32>,

    pub(crate) scatter_count: i32,

    pub(crate) separation: Option<i32>,

    pub(crate) cloud_height: i32,

    pub(crate) radar_outage: Option<i32>,

    pub(crate) debris_min: i32,
    pub(crate) debris_max: i32,

    pub(crate) print_text: Option<bool>,

    pub(crate) ignore_lightning_rod: bool,

    pub(crate) bolt_explosion: Option<Option<String>>,

    pub(crate) clouds: Option<Vec<String>>,
    pub(crate) bolts: Option<Vec<String>>,
    pub(crate) debris: Option<Vec<String>>,

    pub(crate) sounds: Option<Vec<String>>,

    pub(crate) radar_outage_affects: crate::rules::superweapon_targeting::HouseMask,
}

const LIGHTNING_SCATTER_COUNT_LIMIT: i32 = 1024;

const LIGHTNING_DEBRIS_LIMIT: i32 = 256;

impl Default for AresLightningRules {
    fn default() -> Self {
        Self {
            duration: None,
            hit_delay: None,
            scatter_delay: None,
            scatter_count: 1,
            separation: None,
            cloud_height: -1,
            radar_outage: None,
            debris_min: 0,
            debris_max: 0,
            print_text: None,
            ignore_lightning_rod: false,
            bolt_explosion: None,
            clouds: None,
            bolts: None,
            debris: None,
            sounds: None,
            radar_outage_affects: crate::rules::superweapon_targeting::HouseMask::NONE,
        }
    }
}

impl AresLightningRules {

    fn initialize(&mut self) {
        self.debris_min = 2;
        self.debris_max = 4;
        self.ignore_lightning_rod = false;
        self.scatter_count = 1;
        self.radar_outage_affects = crate::rules::superweapon_targeting::HouseMask::ENEMIES;
    }

    fn read_pass(&mut self, section: &IniSection, reads: AresLightningReads) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.duration = section.read_ares_nullable_int("Lightning.Duration", self.duration);
        self.radar_outage =
            section.read_ares_nullable_int("Lightning.RadarOutage", self.radar_outage);
        self.hit_delay = section.read_ares_nullable_int("Lightning.HitDelay", self.hit_delay);
        self.scatter_delay =
            section.read_ares_nullable_int("Lightning.ScatterDelay", self.scatter_delay);
        self.scatter_count = section
            .read_ares_int("Lightning.ScatterCount", self.scatter_count)
            .min(LIGHTNING_SCATTER_COUNT_LIMIT);
        self.separation = section.read_ares_nullable_int("Lightning.Separation", self.separation);
        self.print_text = section.read_ares_nullable_bool("Lightning.PrintText", self.print_text);
        self.ignore_lightning_rod =
            section.read_ares_bool("Lightning.IgnoreLightningRod", self.ignore_lightning_rod);
        self.debris_min = section
            .read_ares_int("Lightning.DebrisMin", self.debris_min)
            .min(LIGHTNING_DEBRIS_LIMIT);
        self.debris_max = section
            .read_ares_int("Lightning.DebrisMax", self.debris_max)
            .min(LIGHTNING_DEBRIS_LIMIT);
        self.cloud_height = section.read_ares_int("Lightning.CloudHeight", self.cloud_height);
        if reads.bolt_explosion.is_some() {
            self.bolt_explosion = reads.bolt_explosion;
        }
        if let Some(mask) = crate::rules::superweapon_targeting::HouseMask::read_ares(
            section,
            "Lightning.RadarOutageAffects",
        ) {
            self.radar_outage_affects = mask;
        }
        if let Some([clouds, bolts, debris, sounds]) = reads.lists {
            self.clouds = clouds;
            self.bolts = bolts;
            self.debris = debris;
            self.sounds = sounds;
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct AresLightningReads {
    pub(crate) bolt_explosion: Option<Option<String>>,
    pub(crate) lists: Option<[Option<Vec<String>>; 4]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSpyPlaneRules {
    pub(crate) plane: Option<String>,
    pub(crate) count: i32,
    pub(crate) mission: crate::rules::mission_data::MissionType,
}

impl Default for AresSpyPlaneRules {
    fn default() -> Self {
        Self {
            plane: None,
            count: 1,
            mission: crate::rules::mission_data::MissionType::SpyplaneApproach,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresDominatorRules {
    pub(crate) capture: bool,
    pub(crate) fire_at_percentage: Option<i32>,
    pub(crate) first_anim_height: i32,
    pub(crate) second_anim_height: i32,
    pub(crate) first_anim: Option<Option<String>>,
    pub(crate) second_anim: Option<Option<String>>,
    pub(crate) control_anim: Option<Option<String>>,
    pub(crate) ripple: bool,
    pub(crate) capture_mind_controlled: bool,
    pub(crate) capture_perma_mind_controlled: bool,
    pub(crate) capture_immune_to_psionics: bool,
    pub(crate) permanent_capture: bool,
}

impl AresDominatorRules {

    fn initialize(&mut self) {
        self.first_anim_height = 750;
        self.second_anim_height = 0;
        self.ripple = true;
        self.capture = true;
        self.capture_mind_controlled = true;
        self.capture_perma_mind_controlled = true;
        self.capture_immune_to_psionics = false;
        self.permanent_capture = true;
    }

    fn read_pass(&mut self, section: &IniSection, anims: [Option<Option<String>>; 3]) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.first_anim_height =
            section.read_ares_int("Dominator.FirstAnimHeight", self.first_anim_height);
        self.second_anim_height =
            section.read_ares_int("Dominator.SecondAnimHeight", self.second_anim_height);
        let [first, second, control] = anims;
        for (read, field) in [
            (first, &mut self.first_anim),
            (second, &mut self.second_anim),
            (control, &mut self.control_anim),
        ] {
            if read.is_some() {
                *field = read;
            }
        }
        self.fire_at_percentage =
            section.read_ares_nullable_int("Dominator.FireAtPercentage", self.fire_at_percentage);
        for (key, field) in [
            ("Dominator.Capture", &mut self.capture),
            ("Dominator.Ripple", &mut self.ripple),
            (
                "Dominator.CaptureMindControlled",
                &mut self.capture_mind_controlled,
            ),
            (
                "Dominator.CapturePermaMindControlled",
                &mut self.capture_perma_mind_controlled,
            ),
            (
                "Dominator.CaptureImmuneToPsionics",
                &mut self.capture_immune_to_psionics,
            ),
            ("Dominator.PermanentCapture", &mut self.permanent_capture),
        ] {
            *field = section.read_ares_bool(key, *field);
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct AresMutateRules {
    pub(crate) explosion: Option<bool>,
    pub(crate) ignore_cyborg: bool,
    pub(crate) ignore_not_human: bool,
    pub(crate) kill_natural: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperWeaponLighting {
    enabled: bool,
    ambient: Option<i32>,
    red: Option<i32>,
    green: Option<i32>,
    blue: Option<i32>,
}

impl Default for AresSuperWeaponLighting {
    fn default() -> Self {
        Self {
            enabled: true,
            ambient: None,
            red: None,
            green: None,
            blue: None,
        }
    }
}

impl AresSuperWeaponLighting {
    fn read_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.enabled = section.read_ares_bool("Light.Enabled", self.enabled);
        self.ambient = section.read_ares_nullable_int("Light.Ambient", self.ambient);
        self.red = section.read_ares_nullable_int("Light.Red", self.red);
        self.green = section.read_ares_nullable_int("Light.Green", self.green);
        self.blue = section.read_ares_nullable_int("Light.Blue", self.blue);
    }

    pub(crate) fn enabled(self) -> bool {
        self.enabled
    }

    pub(crate) fn overrides(self) -> [Option<i32>; 4] {
        [self.ambient, self.red, self.green, self.blue]
            .map(|value| value.filter(|&value| value >= 0))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresNukeRules {
    pub(crate) payload: Option<String>,
    pub(crate) psi_warning: Option<String>,
    pub(crate) take_off: Option<Option<String>>,
    pub(crate) silo_launch: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresChronosphereRules {
    pub(crate) kill_organic: bool,
    pub(crate) kill_teleporters: bool,
    pub(crate) kill_cargo: bool,
    pub(crate) affect_undeployable: bool,
    pub(crate) affect_unwarpable: bool,
    pub(crate) affect_iron_curtain: bool,
    pub(crate) blow_unplaceable: bool,
    pub(crate) reconsider_buildings: bool,

    pub(crate) blast_src: Option<Option<String>>,
    pub(crate) blast_dest: Option<Option<String>>,
}

impl AresChronosphereRules {

    fn initialize(&mut self) {
        self.kill_organic = true;
        self.kill_teleporters = false;
        self.kill_cargo = false;
        self.affect_undeployable = false;
        self.affect_unwarpable = true;
        self.affect_iron_curtain = false;
        self.blow_unplaceable = true;
        self.reconsider_buildings = true;
    }

    fn read_pass(&mut self, section: &IniSection, blasts: [Option<Option<String>>; 2]) {
        let _ares = crate::rules::ares_switch::ares_reads();
        for (key, field) in [
            ("Chronosphere.KillOrganic", &mut self.kill_organic),
            ("Chronosphere.KillTeleporters", &mut self.kill_teleporters),
            ("Chronosphere.KillCargo", &mut self.kill_cargo),
            (
                "Chronosphere.AffectsIronCurtain",
                &mut self.affect_iron_curtain,
            ),
            (
                "Chronosphere.AffectsUnwarpable",
                &mut self.affect_unwarpable,
            ),
            (
                "Chronosphere.AffectsUndeployable",
                &mut self.affect_undeployable,
            ),
            ("Chronosphere.BlowUnplaceable", &mut self.blow_unplaceable),
            (
                "Chronosphere.ReconsiderBuildings",
                &mut self.reconsider_buildings,
            ),
        ] {
            *field = section.read_ares_bool(key, *field);
        }
        let [source, destination] = blasts;
        if source.is_some() {
            self.blast_src = source;
        }
        if destination.is_some() {
            self.blast_dest = destination;
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct AresHandlerReads {

    pub(crate) battery_keep_online: Option<Vec<String>>,
    pub(crate) battery_overpower: Option<Vec<String>>,

    pub(crate) chrono_blasts: [Option<Option<String>>; 2],

    pub(crate) dominator_anims: [Option<Option<String>>; 3],

    pub(crate) warhead: Option<Option<String>>,

    pub(crate) nuke_defaults: Option<(Option<String>, Option<String>)>,

    pub(crate) nuke: [Option<Option<String>>; 3],

    pub(crate) spy_plane_default: Option<Option<String>>,

    pub(crate) spy_plane_type: Option<Option<String>>,

    pub(crate) lightning: AresLightningReads,

    pub(crate) emp_pulse_ball: Option<Option<String>>,
    pub(crate) emp_pulse_cannons: Option<Vec<String>>,

    pub(crate) drop_pod_types: Option<Vec<TechnoTypeReference>>,

    pub(crate) paradrop: Option<AresParaDropRules>,
}

impl Default for AresSuperWeaponLaunch {
    fn default() -> Self {
        Self {
            radar_event: true,
            group: 0,
            range: ((-1.0_f32).to_bits(), -1),
            protect_duration: None,
            protect_power_outage: None,
            protect_fade_sound_time: None,
            sonar_delay: 0,
            battery_power: 0,
            battery_keep_online: Vec::new(),
            battery_overpower: Vec::new(),
            post_dependent: String::new(),
            chronosphere: AresChronosphereRules::default(),
            warhead: None,
            damage: None,
            nuke: AresNukeRules::default(),
            lighting: AresSuperWeaponLighting::default(),
            mutate: AresMutateRules::default(),
            deferment: None,
            dominator: AresDominatorRules::default(),
            spy_plane: AresSpyPlaneRules::default(),
            lightning: AresLightningRules::default(),
            emp_pulse: AresEMPulseRules::default(),
            drop_pod: AresDropPodRules::default(),
            paradrop: AresParaDropRules::default(),
        }
    }
}

impl AresSuperWeaponLaunch {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        kind: Option<&str>,
        initialized: bool,
        reads: AresHandlerReads,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let is = |name: &str| kind.is_some_and(|kind| kind.eq_ignore_ascii_case(name));
        if initialized && is("PsychicReveal") {
            self.radar_event = false;
        }
        if initialized && is("SonarPulse") {

            self.radar_event = false;
            self.sonar_delay = 60;
        }
        if initialized && is("ChronoSphere") {
            self.chronosphere.initialize();
        }
        if initialized && is("PsychicDominator") {
            self.dominator.initialize();
        }
        if initialized && is("LightningStorm") {
            self.lightning.initialize();
        }
        if initialized && is("EMPulse") {

            self.emp_pulse.max_count = 1;
            self.emp_pulse.linked = false;
            self.emp_pulse.target_self = false;
        }
        if initialized
            && is("SpyPlane")
            && let Some(plane) = reads.spy_plane_default.clone()
        {

            self.spy_plane = AresSpyPlaneRules {
                plane,
                ..AresSpyPlaneRules::default()
            };
            self.radar_event = false;
        }
        if initialized && (is("ParaDrop") || is("AmerParaDrop")) {

            self.radar_event = false;
        }
        if initialized && is("GeneticConverter") {

            self.mutate.kill_natural = true;
            self.mutate.ignore_cyborg = false;
            self.mutate.ignore_not_human = false;
        }
        if initialized
            && is("MultiMissile")
            && let Some((payload, psi_warning)) = reads.nuke_defaults
        {
            self.nuke.payload = payload;
            self.nuke.psi_warning = psi_warning;
            self.nuke.silo_launch = true;
        }
        self.radar_event = section.read_ares_bool("SW.CreateRadarEvent", self.radar_event);

        if let Some((width, height)) = read_ares_sw_range(section) {
            self.range = (width.to_bits(), height);
        }

        self.lighting.read_pass(section);

        self.post_dependent =
            section.read_string_with("SW.PostDependent", 0x19, self.post_dependent.clone(), {
                |_, value| {
                    if crate::rules::ini_parser::is_native_none_type_name(value) {
                        String::new()
                    } else {
                        value.to_owned()
                    }
                }
            });

        if reads.warhead.is_some() {
            self.warhead = reads.warhead;
        }
        self.damage = section.read_ares_nullable_int("SW.Damage", self.damage);
        self.deferment = section.read_ares_nullable_int("SW.Deferment", self.deferment);
        self.group = section.read_ares_int("SW.Group", self.group);
        if is("ChronoSphere") {
            self.chronosphere.read_pass(section, reads.chrono_blasts);
        } else if is("PsychicDominator") {
            self.dominator.read_pass(section, reads.dominator_anims);
        } else if is("GeneticConverter") {

            let mutate = &mut self.mutate;
            mutate.explosion =
                section.read_ares_nullable_bool("Mutate.Explosion", mutate.explosion);
            mutate.ignore_cyborg =
                section.read_ares_bool("Mutate.IgnoreCyborg", mutate.ignore_cyborg);
            mutate.ignore_not_human =
                section.read_ares_bool("Mutate.IgnoreNotHuman", mutate.ignore_not_human);
            mutate.kill_natural = section.read_ares_bool("Mutate.KillNatural", mutate.kill_natural);
        } else if is("MultiMissile") {

            let [payload, take_off, psi_warning] = reads.nuke;
            if let Some(payload) = payload {
                self.nuke.payload = payload;
            }
            if take_off.is_some() {
                self.nuke.take_off = take_off;
            }
            if let Some(psi_warning) = psi_warning {
                self.nuke.psi_warning = psi_warning;
            }
            self.nuke.silo_launch =
                section.read_ares_bool("Nuke.SiloLaunch", self.nuke.silo_launch);
        } else if is("SpyPlane") {

            let spy_plane = &mut self.spy_plane;

            spy_plane.count = section
                .read_ares_int("SpyPlane.Count", spy_plane.count)
                .min(PARADROP_PLANE_LIMIT);
            if let Some(plane) = reads.spy_plane_type {
                spy_plane.plane = plane;
            }
            if let Some(mission) = section
                .read_name("SpyPlane.Mission", 2048)
                .and_then(crate::rules::mission_data::MissionType::from_map_name)
            {
                spy_plane.mission = mission;
            }
        } else if is("LightningStorm") {
            self.lightning.read_pass(section, reads.lightning);
        } else if is("EMPulse") {
            self.emp_pulse
                .read_pass(section, reads.emp_pulse_ball, reads.emp_pulse_cannons);
        } else if is("DropPod") {

            let drop_pod = &mut self.drop_pod;
            drop_pod.minimum = section.read_ares_nullable_int("DropPod.Minimum", drop_pod.minimum);
            drop_pod.maximum = section.read_ares_nullable_int("DropPod.Maximum", drop_pod.maximum);
            drop_pod.veterancy =
                section.read_ares_double_bits("DropPod.Veterancy", drop_pod.veterancy);
            if let Some(types) = reads.drop_pod_types {
                drop_pod.types = types;
            }
        } else if is("ParaDrop") || is("AmerParaDrop") {
            if let Some(paradrop) = reads.paradrop {
                self.paradrop = paradrop;
            }
        } else if is("HunterSeeker") {

            self.radar_event = false;
        } else if is("Firestorm") {

            self.radar_event = false;
        } else if is("Protect") {
            self.protect_duration =
                section.read_ares_nullable_int("Protect.Duration", self.protect_duration);
            self.protect_power_outage =
                section.read_ares_nullable_int("Protect.PowerOutage", self.protect_power_outage);
            self.protect_fade_sound_time = section
                .read_ares_nullable_int("Protect.PlayFadeSoundTime", self.protect_fade_sound_time);
        } else if is("SonarPulse") {
            self.sonar_delay = section.read_int("SonarPulse.Delay", self.sonar_delay);
        } else if is("Battery") {
            self.battery_power = section.read_ares_int("Battery.Power", self.battery_power);
            if let Some(keep_online) = reads.battery_keep_online {
                self.battery_keep_online = keep_online;
            }
            if let Some(overpower) = reads.battery_overpower {
                self.battery_overpower = overpower;
            }
        }
    }

    pub(crate) fn post_dependent(&self) -> &str {
        &self.post_dependent
    }

    pub(crate) fn chronosphere(&self) -> &AresChronosphereRules {
        &self.chronosphere
    }

    pub(crate) fn warhead(&self) -> Option<Option<&str>> {
        self.warhead.as_ref().map(Option::as_deref)
    }

    pub(crate) fn damage(&self) -> Option<i32> {
        self.damage
    }

    pub(crate) fn nuke(&self) -> &AresNukeRules {
        &self.nuke
    }

    pub(crate) fn lighting(&self) -> AresSuperWeaponLighting {
        self.lighting
    }

    pub(crate) fn mutate(&self) -> AresMutateRules {
        self.mutate
    }

    pub(crate) fn deferment(&self) -> Option<i32> {
        self.deferment
    }

    pub(crate) fn spy_plane(&self) -> &AresSpyPlaneRules {
        &self.spy_plane
    }

    pub(crate) fn dominator(&self) -> &AresDominatorRules {
        &self.dominator
    }

    pub(crate) fn lightning(&self) -> &AresLightningRules {
        &self.lightning
    }

    pub(crate) fn emp_pulse(&self) -> &AresEMPulseRules {
        &self.emp_pulse
    }

    pub(crate) fn drop_pod(&self) -> &AresDropPodRules {
        &self.drop_pod
    }

    pub(crate) fn paradrop(&self) -> &AresParaDropRules {
        &self.paradrop
    }

    pub(crate) fn radar_event(&self) -> bool {
        self.radar_event
    }

    pub(crate) fn group(&self) -> i32 {
        self.group
    }

    pub(crate) fn range(&self) -> (f32, i32) {
        (f32::from_bits(self.range.0), self.range.1)
    }

    pub(crate) fn range_or_radius(&self, default_radius: i32) -> (f32, i32) {
        sw_range_or_radius(self.range(), default_radius)
    }

    pub(crate) fn protect_duration(&self) -> Option<i32> {
        self.protect_duration
    }

    pub(crate) fn protect_power_outage(&self) -> Option<i32> {
        self.protect_power_outage
    }

    pub(crate) fn protect_fade_sound_time(&self) -> Option<i32> {
        self.protect_fade_sound_time
    }

    pub(crate) fn sonar_delay(&self) -> i32 {
        self.sonar_delay
    }

    pub(crate) fn battery_power(&self) -> i32 {
        self.battery_power
    }

    pub(crate) fn battery_keep_online(&self) -> &[String] {
        &self.battery_keep_online
    }

    pub(crate) fn battery_overpower(&self) -> &[String] {
        &self.battery_overpower
    }
}

impl AresSuperWeaponMetadata {
    pub(super) fn project(
        availability: &AresSuperWeaponAvailability,
        native_auxiliary: Option<&str>,
        buildings: Option<&SuperWeaponBuildingRequirements>,
        charge: &AresSuperWeaponCharge,
        influence: &crate::rules::superweapon_influence::SuperWeaponInfluence,
        targeting: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
        launch: &AresSuperWeaponLaunch,
    ) -> Self {
        Self {
            availability: availability.clone(),
            native_auxiliary: native_auxiliary.map(str::to_owned),
            buildings: buildings.cloned(),
            charge: charge.clone(),
            influence: influence.clone(),
            targeting,
            launch: launch.clone(),
        }
    }

    pub(crate) fn launch(&self) -> &AresSuperWeaponLaunch {
        &self.launch
    }

    pub(crate) fn availability(&self) -> &AresSuperWeaponAvailability {
        &self.availability
    }
    pub(crate) fn native_auxiliary(&self) -> Option<&str> {
        self.native_auxiliary.as_deref()
    }
    pub(crate) fn building_requirements(&self) -> Option<&SuperWeaponBuildingRequirements> {
        self.buildings.as_ref()
    }

    pub(crate) fn charge(&self) -> &AresSuperWeaponCharge {
        &self.charge
    }

    pub(crate) fn influence(&self) -> &crate::rules::superweapon_influence::SuperWeaponInfluence {
        &self.influence
    }

    pub(crate) fn targeting(
        &self,
    ) -> crate::rules::superweapon_targeting::AresSuperWeaponTargetingState {
        self.targeting
    }
}

impl Default for AresSuperWeaponAvailability {
    fn default() -> Self {
        Self {
            allow_player: true,
            allow_ai: true,
            required_houses: u32::MAX,
            forbidden_houses: 0,
            shots: -1,
            always_granted: false,
        }
    }
}

impl AresSuperWeaponAvailability {
    pub(crate) fn read_allowance_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.allow_player = section.read_ares_bool("SW.AllowPlayer", self.allow_player);
        self.allow_ai = section.read_ares_bool("SW.AllowAI", self.allow_ai);
        self.always_granted = section.read_ares_bool("SW.AlwaysGranted", self.always_granted);
    }

    pub(crate) fn always_granted(&self) -> bool {
        self.always_granted
    }

    pub(crate) fn read_house_pass(&mut self, mut read: impl FnMut(&str, u32) -> u32) {
        self.required_houses = read("SW.RequiredHouses", self.required_houses);
        self.forbidden_houses = read("SW.ForbiddenHouses", self.forbidden_houses);
    }

    pub(crate) fn read_shots_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.shots = section.read_ares_int("SW.Shots", self.shots);
    }

    pub(crate) fn allows_shots(&self, count: i32) -> bool {
        self.shots < 0 || count < self.shots
    }

    pub(crate) fn allows_controller(&self, player: bool) -> bool {
        if player {
            self.allow_player
        } else {
            self.allow_ai
        }
    }

    pub(crate) fn allows_country(&self, index: i32) -> bool {
        let bit = 1u32.wrapping_shl(index as u32);
        self.required_houses & bit != 0 && self.forbidden_houses & bit == 0
    }
}

impl SuperWeaponBuildingRequirements {
    pub fn allows(&self, mut present: impl FnMut(&str) -> bool) -> bool {
        (self.auxiliary.is_empty() || self.auxiliary.iter().any(|id| present(id)))
            && !self.negative.iter().any(|id| present(id))
    }
}

#[cfg(feature = "phobos")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PhobosSuperWeaponAvailability {
    tech_level: i32,
    aux_technos: Vec<String>,
    neg_technos: Vec<String>,
}

#[cfg(feature = "phobos")]
impl PhobosSuperWeaponAvailability {
    pub(crate) fn tech_level(&self) -> i32 {
        self.tech_level
    }

    pub(crate) fn set_tech_level(&mut self, level: i32) {
        self.tech_level = level;
    }

    pub(crate) fn set_aux_technos(&mut self, technos: Vec<String>) {
        self.aux_technos = technos;
    }

    pub(crate) fn set_neg_technos(&mut self, technos: Vec<String>) {
        self.neg_technos = technos;
    }

    pub(crate) fn allows_tech_level(&self, level: i32) -> bool {
        level >= self.tech_level
    }

    pub(crate) fn allows_technos(&self, mut present: impl FnMut(&str) -> bool) -> bool {
        (self.aux_technos.is_empty() || self.aux_technos.iter().any(|id| present(id)))
            && !self.neg_technos.iter().any(|id| present(id))
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn paradrop_counts_clamp_at_the_plane_limit() {
        use crate::rules::ini_parser::IniFile;
        let ini = IniFile::from_str(
            "[Drop]\nParaDrop.Count=1000000\nParaDrop.Soviet.Count=-5\n\
             ParaDrop.Russians.Count=1000000\n",
        );
        let mut paradrop = AresParaDropRules::default();
        paradrop.read_pass(
            ini.section_or_empty("Drop"),
            &["Soviet".to_owned()],
            &[("Russians".to_owned(), 0)],
            |_| None,
            |_| None,
        );
        let count = |owner| paradrop.planes(&owner).map(<[_]>::len);
        let limit = Some(PARADROP_PLANE_LIMIT as usize);
        assert_eq!(count(AresParaDropOwner::Default), limit);
        assert_eq!(count(AresParaDropOwner::Side(0)), Some(0));
        assert_eq!(
            count(AresParaDropOwner::Country("Russians".to_owned())),
            limit
        );
    }

    #[test]
    fn huge_lightning_counts_clamp_at_their_limits() {
        use crate::rules::ini_parser::IniFile;
        let ini = IniFile::from_str(
            "[Storm]\nLightning.ScatterCount=2147483647\n\
             Lightning.DebrisMin=2147483647\nLightning.DebrisMax=2147483647\n",
        );
        let mut lightning = AresLightningRules::default();
        lightning.read_pass(ini.section_or_empty("Storm"), AresLightningReads::default());
        assert_eq!(lightning.scatter_count, LIGHTNING_SCATTER_COUNT_LIMIT);
        assert_eq!(
            (lightning.debris_min, lightning.debris_max),
            (LIGHTNING_DEBRIS_LIMIT, LIGHTNING_DEBRIS_LIMIT)
        );
    }

    #[test]
    fn a_huge_spy_plane_count_clamps_at_the_plane_limit() {
        use crate::rules::ini_parser::IniFile;
        let ini = IniFile::from_str("[Spy]\nSpyPlane.Count=2147483647\n");
        let mut launch = AresSuperWeaponLaunch::default();
        launch.read_pass(
            ini.section_or_empty("Spy"),
            Some("SpyPlane"),
            true,
            AresHandlerReads::default(),
        );
        assert_eq!(launch.spy_plane().count, PARADROP_PLANE_LIMIT);
    }

    #[test]
    fn ares_superweapon_eva_uses_fixed_catalog_defaults_and_ordered_retention() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
        use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
        use std::sync::Arc;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let eva = Arc::new(EvaRegistry::from_ini(&IniFile::from_str(
            "[DialogList]\n0=EVA_HunterSeekerReady\n1=EVA_HunterSeekerLaunched\n\
             2=EVA_HunterSeekerDetected\n3=Custom\n4=none\n",
        )));
        let root = IniFile::from_str(
            "[SuperWeaponTypes]\n0=Seek\n1=Plain\n2=Strike\n3=Delivery\n4=Late\n\
             [Seek]\nType=HunterSeeker\nEVA.Ready=Custom\nEVA.Activated=none\n\
             [Plain]\nType=HunterSeeker\n[Strike]\nType=GenericWarhead\n\
             [Delivery]\nType=UnitDelivery\n",
        );
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            root,
            None,
            IniFile::empty(),
            Arc::new(SoundRegistry::from_ini(&IniFile::empty())),
            eva,
        )
        .unwrap();

        let map = IniFile::from_str(
            "[Seek]\nEVA.Ready=UNKNOWN\nEVA.Activated=?invalid\nEVA.Detected=<none>\n\
             [Late]\nType=HunterSeeker\n",
        );
        let (rules, ..) = owner
            .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &map)
            .unwrap()
            .into_parts();
        let seek = rules.super_weapon("Seek").unwrap().ares_eva().unwrap();
        assert_eq!(
            (seek.ready(), seek.activated(), seek.detected()),
            (Some("Custom"), Some("none"), None)
        );
        let plain = rules.super_weapon("Plain").unwrap().ares_eva().unwrap();
        assert_eq!(
            (plain.ready(), plain.activated(), plain.detected()),
            (
                Some("EVA_HunterSeekerReady"),
                Some("EVA_HunterSeekerLaunched"),
                Some("EVA_HunterSeekerDetected")
            )
        );
        use crate::rules::superweapon_targeting::{AiTargetingMode, HouseMask};
        let policy = |name| rules.super_weapon_target_policy(name).unwrap();
        assert_eq!(
            (policy("Plain").mode(), policy("Plain").affects_house()),
            (AiTargetingMode::HunterSeeker, HouseMask::ENEMIES)
        );
        assert_eq!(
            (policy("Late").mode(), policy("Late").affects_house()),
            (AiTargetingMode::None, HouseMask::ALL)
        );
        for name in ["Strike", "Delivery", "Late"] {
            let eva = rules.super_weapon(name).unwrap().ares_eva().unwrap();
            assert_eq!(
                (eva.ready(), eva.activated(), eva.detected()),
                (None, None, None)
            );
        }
        let saved =
            crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        let restored = crate::util::save_codec::deserialize(&saved).unwrap();
        let restored = owner.project_saved_scenario_rules(&restored).unwrap();
        assert_eq!(
            rules.super_weapon("Seek").unwrap().ares_eva(),
            restored.super_weapon("Seek").unwrap().ares_eva()
        );
    }

    #[test]
    fn ares_refusal_messages_retain_layers_and_resolve_registered_none_before_sentinel() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        let base = IniFile::from_str(
            "[Colors]\nnone=0,255,255\nGold=85,255,255\n\
             [SuperWeaponTypes]\n0=Strike\n1=Clear\n\
             [Strike]\nType=GenericWarhead\nMessage.Color=none\nMessage.FirerColor=yes\n\
             Message.CannotFire=123456789012345678901234567890 TARGET\n\
             Message.InsufficientFunds=MSG:Funds\n\
             [Clear]\nType=GenericWarhead\nMessage.Color=Gold\n",
        );
        let mut layers = RulesLayerStack::new(base);
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(
            "[Strike]\nMessage.Color=Unknown\nMessage.FirerColor=?invalid\nMessage.CannotFire=\n\
             [Clear]\nMessage.Color=<none>\n",
        ));
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.super_weapon_target_policy("Strike").unwrap().mode(),
            crate::rules::superweapon_targeting::AiTargetingMode::Offensive,
            "handler initialization supplies the default mode in the metadata owner",
        );
        let strike = rules.super_weapon("Strike").unwrap().ares_messages();
        assert_eq!(
            strike.color_scheme(),
            0,
            "the registered none is a real colour; Find(name, 1) gives 2i"
        );
        assert!(strike.firer_color());
        assert_eq!(strike.cannot_fire(), "123456789012345678901234567890 ");
        assert_eq!(strike.insufficient_funds(), "MSG:Funds");
        let clear = rules.super_weapon("Clear").unwrap().ares_messages();
        assert_eq!(clear.color_scheme(), -1, "unregistered <none> clears");
        assert!(!clear.firer_color());
        assert!(clear.cannot_fire().is_empty() && clear.insufficient_funds().is_empty());
    }

    use crate::rules::ini_parser::IniFile;

    #[test]
    fn ares_common_labels_charge_and_launch_fields_retain_ordered_layers() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let base = IniFile::from_str(
            "[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=10\n\
             [SuperWeaponTypes]\n0=Seek\n1=Cell\n2=Shield\n\
             [Seek]\nType=HunterSeeker\nSW.CreateRadarEvent=yes\nText.Hold=TXT_WAIT\n\
             EVA.Impatient=Hurry\n\
             [Cell]\nType=Battery\nBattery.Power=40\nBattery.KeepOnline=PLANT,LATER\n\
             SW.Group=3\nMessage.Launch=MSG:Launch\nSW.ChargeToDrainRatio=2\nSW.Range=4.5\n\
             Money.DrainAmount=-7\nSW.Unstoppable=yes\nSW.AlwaysGranted=yes\n\
             [Shield]\nType=Protect\nProtect.Duration=300\nSW.AnimationHeight=-2\n",
        );
        let mut layers = RulesLayerStack::new(base);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[Cell]\nSW.ChargeToDrainRatio=bad\nSW.Group=x\nBattery.KeepOnline=\n\
                 Text.Preparing=TXT_PREP\nEVA.SelectTarget=none\n\
                 [Shield]\nProtect.Duration=?\n",
            ),
        );
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        let mut rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        let eva = crate::rules::sound_ini::EvaRegistry::from_ini(&IniFile::from_str(
            "[DialogList]\n0=EVA_SelectTarget\n1=Hurry\n",
        ));
        rules.bind_type_eva_references(processed.ini(), &eva);
        let metadata = |name| rules.super_weapon_metadata(name).unwrap();
        let seek = rules.super_weapon("Seek").unwrap();
        assert_eq!(
            (seek.ares_texts().ready(), seek.ares_texts().hold()),
            ("TXT_RELEASE", "TXT_WAIT"),
            "Initialize10072990 replaces Ready before the read"
        );
        assert!(
            !metadata("Seek").launch().radar_event(),
            "10072A30 hard-codes it after the common read"
        );
        assert_eq!(
            (
                seek.impatient_eva.as_deref(),
                seek.select_target_eva.as_deref()
            ),
            (Some("Hurry"), Some("EVA_SelectTarget"))
        );
        let cell = rules.super_weapon("Cell").unwrap();
        let launch = metadata("Cell").launch();
        assert_eq!(
            (launch.group(), launch.battery_power(), launch.range()),
            (3, 40, (4.5, 0))
        );
        assert_eq!(launch.battery_keep_online(), ["PLANT".to_owned()]);
        assert!(launch.radar_event());
        let charge = metadata("Cell").charge();
        assert_eq!(
            charge
                .charge_to_drain_ratio(crate::util::native_x87::NativeF64Bits::ONE)
                .bits(),
            2.0_f64.to_bits()
        );
        assert_eq!(charge.money_drain(), (-7, 0));
        assert!(charge.unstoppable() && metadata("Cell").availability().always_granted());
        assert_eq!(
            cell.ares_messages().label(AresSuperWeaponMessage::Launch),
            "MSG:Launch"
        );
        assert_eq!(cell.ares_texts().preparing(), "TXT_PREP");
        assert_eq!(cell.ares_texts().active(), "TXT_FIRESTORM_ON");
        assert_eq!(cell.select_target_eva, None, "an explicit none clears");
        let shield = rules.super_weapon("Shield").unwrap();
        assert_eq!(metadata("Shield").launch().protect_duration(), Some(300));
        assert_eq!(
            shield.presentation.height, -2,
            "the read follows Initialize's 5"
        );
        assert_eq!(
            shield.ares_eva().unwrap().ready(),
            None,
            "the stock lines are absent from this catalog"
        );
    }

    #[test]
    fn parse_lightning_storm_special() {

        let ini_text = "\
[LightningStormSpecial]
UIName=Name:Storm
Name=Lightning Storm
Type=LightningStorm
RechargeTime=10
SidebarImage=BOLTICON
Action=LightningStorm
IsPowered=yes
ShowTimer=yes
DisableableFromShell=yes
";
        let ini = IniFile::from_str(ini_text);
        let section = ini.section("LightningStormSpecial").unwrap();
        let sw = SuperWeaponType::from_ini_section("LightningStormSpecial", section);
        assert_eq!(sw.kind, SuperWeaponKind::LightningStorm);
        assert_eq!(sw.recharge_time_frames, 9000);
        assert!(sw.is_powered);
        assert!(sw.show_timer);
        assert!(sw.disableable_from_shell);
        assert_eq!(sw.flash_sidebar_tab_frames, -1);

        assert_eq!(sw.ui_name.as_deref(), Some("Name:Storm"));
        assert_eq!(sw.sidebar_image.as_deref(), Some("BOLTICON"));
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_battle_superweapon_fields_follow_production_rules_reader() {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let nuke = retail.rules.super_weapon("NukeSpecial").unwrap();
        assert_eq!(nuke.range, 7.0);
        assert_eq!(nuke.line_multiplier, 2);
        for id in [
            "ForceShieldSpecial",
            "SpyPlaneSpecial",
            "PsychicRevealSpecial",
        ] {
            assert_eq!(
                retail
                    .rules
                    .super_weapon(id)
                    .expect("retail SuperWeaponType")
                    .flash_sidebar_tab_frames,
                120,
                "the selected retail map pass omits this RULESMD value"
            );
        }
        assert_eq!(
            nuke.flash_sidebar_tab_frames, -1,
            "a type without the key keeps the constructor default"
        );

        let patch = IniFile::from_str("[ForceShieldSpecial]\nFlashSidebarTabFrames=0\n");
        let Some(overridden) =
            crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
        else {
            return;
        };
        assert_eq!(
            overridden
                .rules
                .super_weapon("ForceShieldSpecial")
                .unwrap()
                .flash_sidebar_tab_frames,
            0
        );
    }

    #[test]
    fn parse_unknown_type_keeps_the_native_constructor_dispatch() {
        let ini_text = "\
[BogusWeapon]
Type=BogusType
";
        let ini = IniFile::from_str(ini_text);
        let section = ini.section("BogusWeapon").unwrap();
        let sw = SuperWeaponType::from_ini_section("BogusWeapon", section);
        assert_eq!(sw.kind, SuperWeaponKind::NoEffect);
        assert_eq!(sw.kind.native_index(), -1);
        assert_eq!(sw.recharge_time_frames, CTOR_RECHARGE_FRAMES);
        assert!(sw.generic_warhead.is_none() && sw.unit_delivery.is_none());
    }

    #[test]
    fn parse_ares_generic_warhead() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini =
            IniFile::from_str("[Strike]\nType=GenericWarhead\nSW.Warhead=Payload\nSW.Damage=75\n");
        let sw = SuperWeaponType::from_ini_section("Strike", ini.section("Strike").unwrap());
        assert_eq!(
            sw.kind.native_index(),
            -1,
            "extensions have no retail Type index"
        );
        assert_eq!(sw.generic_warhead.as_ref().unwrap().damage, 75);
        assert_eq!(sw.action.as_deref(), Some("Attack"));
        let defaults = IniFile::from_str("[Default]\nType=gEnErIcWaRhEaD\n");
        let default_sw =
            SuperWeaponType::from_ini_section("Default", defaults.section("Default").unwrap());
        assert_eq!(default_sw.generic_warhead.as_ref().unwrap().damage, 0);
    }

    #[test]
    fn ares_psychic_reveal_targets_unless_its_range_is_the_whole_map() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str(
            "[CombatDamage]\nPsychicRevealRadius=2\n[SuperWeaponTypes]\n0=ScanSpecial\n1=Plain\n2=Whole\n3=DefaultRange\n\
             [ScanSpecial]\nType=PsychicReveal\nAction=Custom\nSW.Range=12\n\
             [Plain]\nType=PsychicReveal\nAction=None\n\
             [Whole]\nType=PsychicReveal\nAction=PsychicReveal\nSW.Range=-1\n\
             [DefaultRange]\nType=PsychicReveal\nSW.Range=-1,-1\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
        let action = |id| rules.super_weapon(id).unwrap().action.as_deref();
        assert_eq!(action("ScanSpecial"), Some("PsychicReveal"));
        assert_eq!(action("Plain"), Some("PsychicReveal"));
        assert_eq!(action("Whole"), None);
        assert_eq!(action("DefaultRange"), Some("PsychicReveal"));
    }

    #[test]
    fn stock_way_keeps_unrecognized_types_without_extension_payloads() {
        let ini = IniFile::from_str(
            "[Strike]\nType=GenericWarhead\nSW.Warhead=Payload\nSW.Damage=75\n\
             [Delivery]\nType=UnitDelivery\nDeliver.Types=UNIT\n\
             [Reveal]\nType=PsychicReveal\nMoney.Amount=-500\nRechargeTime=2\n\
             Action=PsychicReveal\nRange=7\nLineMultiplier=2\nSW.RequiresTarget=unknown-mask\n",
        );
        for id in ["Strike", "Delivery"] {
            let sw = SuperWeaponType::from_ini_section(id, ini.section(id).unwrap());
            assert_eq!(sw.kind, SuperWeaponKind::NoEffect);
            assert!(sw.generic_warhead.is_none() && sw.unit_delivery.is_none());
            assert!(sw.action.is_none());
            assert_eq!(sw.money_amount, 0);
        }
        let stock = SuperWeaponType::from_ini_section("Reveal", ini.section("Reveal").unwrap());
        assert_eq!(stock.kind, SuperWeaponKind::PsychicReveal);
        assert_eq!(stock.recharge_time_frames, 1800);
        assert_eq!(stock.action.as_deref(), Some("PsychicReveal"));
        assert_eq!(stock.range, 7.0);
        assert_eq!(stock.line_multiplier, 2);
        assert_eq!(stock.money_amount, 0);
        assert!(stock.generic_warhead.is_none());
        assert!(stock.unit_delivery.is_none());
    }

    #[test]
    fn stock_way_reads_type_drop_pod_as_no_type() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[Drop]\nType=DropPod\nDropPod.Types=MTNK\n",
        );
        let sw = SuperWeaponType::from_ini_section("Drop", ini.section("Drop").unwrap());
        assert_eq!(sw.kind, SuperWeaponKind::NoEffect);
        assert!(!sw.kind.is_extension());
    }
}
