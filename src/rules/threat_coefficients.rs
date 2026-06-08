use super::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ThreatCoefficients([NativeF64Bits; 5]);

impl Default for ThreatCoefficients {
    fn default() -> Self {

        Self([NativeF64Bits::POSITIVE_ZERO; 5])
    }
}

impl ThreatCoefficients {
    const KEYS: [&str; 5] = [
        "MyEffectivenessCoefficient",
        "TargetEffectivenessCoefficient",
        "TargetSpecialThreatCoefficient",
        "TargetStrengthCoefficient",
        "TargetDistanceCoefficient",
    ];

    pub(crate) fn read_defaults(&mut self, section: &IniSection) {
        for (key, value) in Self::KEYS.into_iter().zip(&mut self.0) {
            *value = section.read_double_bits(&format!("{key}Default"), *value);
        }
    }

    pub(crate) fn read_type(&mut self, section: &IniSection, defaults: Self) {
        for ((key, value), fallback) in Self::KEYS.into_iter().zip(&mut self.0).zip(defaults.0) {

            let magnitude = value.bits() & 0x7fff_ffff_ffff_ffff;
            let default = if magnitude == 0 || magnitude > 0x7ff0_0000_0000_0000 {
                fallback
            } else {
                *value
            };
            *value = section.read_double_bits(key, default);
        }
    }

    pub(crate) fn my_effectiveness(self) -> f64 {
        f64::from_bits(self.0[0].bits())
    }

    pub(crate) fn target_effectiveness(self) -> f64 {
        f64::from_bits(self.0[1].bits())
    }

    pub(crate) fn target_special_threat(self) -> f64 {
        f64::from_bits(self.0[2].bits())
    }

    pub(crate) fn target_strength(self) -> f64 {
        f64::from_bits(self.0[3].bits())
    }

    pub(crate) fn target_distance(self) -> f64 {
        f64::from_bits(self.0[4].bits())
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "threat_coefficients_tests.rs"]
mod tests;
