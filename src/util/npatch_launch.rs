use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpatchSetting {

    #[default]
    Auto,

    On,

    Off,
}

impl NpatchSetting {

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
        for setting in [NpatchSetting::Auto, NpatchSetting::On, NpatchSetting::Off] {
            assert_eq!(NpatchSetting::from_ini_text(setting.ini_value()), setting);
        }
        for text in ["yes", "TRUE", "1", " on "] {
            assert_eq!(
                NpatchSetting::parse(text),
                Some(NpatchSetting::On),
                "{text}"
            );
        }
        for text in ["no", "False", "0", "off"] {
            assert_eq!(
                NpatchSetting::parse(text),
                Some(NpatchSetting::Off),
                "{text}"
            );
        }
        assert_eq!(
            NpatchSetting::from_ini_text("sometimes"),
            NpatchSetting::Auto
        );
        assert_eq!(NpatchSetting::parse(""), None);
    }
}
