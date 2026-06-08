use std::sync::atomic::{AtomicBool, Ordering};

static SHIPS_ARES: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AresSetting {

    #[default]
    Auto,

    On,

    Off,
}

impl AresSetting {

    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::On => "On",
            Self::Off => "Off",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "on" | "yes" | "true" | "1" => Some(Self::On),
            "off" | "no" | "false" | "0" => Some(Self::Off),
            _ => None,
        }
    }

    pub fn from_ini_text(text: &str) -> Self {
        Self::parse(text).unwrap_or_default()
    }

    pub const fn where_it_decides(self, auto_mounts: bool, keys_kept_off: bool) -> Self {
        match self {
            Self::On if !auto_mounts => Self::On,
            Self::Off if auto_mounts || keys_kept_off => Self::Off,
            _ => Self::Auto,
        }
    }
}

pub fn open_for_play(ships_ares: bool) {
    SHIPS_ARES.store(ships_ares, Ordering::Relaxed);
}

pub fn game_ships_ares() -> bool {
    SHIPS_ARES.load(Ordering::Relaxed)
}
