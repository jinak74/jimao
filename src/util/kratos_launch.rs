use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KratosSetting {

    #[default]
    Auto,

    On,

    Off,
}

impl KratosSetting {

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
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn the_written_values_round_trip_and_unknown_reads_auto() {
        for setting in [KratosSetting::Auto, KratosSetting::On, KratosSetting::Off] {
            assert_eq!(KratosSetting::from_ini_text(setting.ini_value()), setting);
        }
        for text in ["yes", "TRUE", "1", " on "] {
            assert_eq!(KratosSetting::parse(text), Some(KratosSetting::On), "{text}");
        }
        for text in ["no", "False", "0", "off"] {
            assert_eq!(KratosSetting::parse(text), Some(KratosSetting::Off), "{text}");
        }
        assert_eq!(KratosSetting::from_ini_text("sometimes"), KratosSetting::Auto);
        assert_eq!(KratosSetting::parse(""), None);
    }
}
