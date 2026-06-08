use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingLightRules {
    visibility_leptons: i32,
    intensity_units: i32,
    tint_units: [i32; 3],
}

impl Default for BuildingLightRules {
    fn default() -> Self {
        Self {
            visibility_leptons: 5000,
            intensity_units: 0,

            tint_units: [1_000_000; 3],
        }
    }
}

impl BuildingLightRules {
    pub const fn visibility_leptons(self) -> i32 {
        self.visibility_leptons
    }

    pub const fn intensity_units(self) -> i32 {
        self.intensity_units
    }

    pub const fn tint_units(self) -> [i32; 3] {
        self.tint_units
    }

    pub(crate) fn read_pass(&mut self, section: &IniSection) {
        self.visibility_leptons = section.read_int("LightVisibility", self.visibility_leptons);
        self.intensity_units = read_units(section, "LightIntensity", self.intensity_units);
        for (field, key) in
            self.tint_units
                .iter_mut()
                .zip(["LightRedTint", "LightGreenTint", "LightBlueTint"])
        {
            *field = read_units(section, key, *field);
        }
    }
}

fn read_units(section: &IniSection, key: &str, current: i32) -> i32 {

    let value = section.read_double(key, f64::from(current / 1000));
    X87::ftol_i32_low_masked(X87::load_f64(NativeF64Bits::from_bits(
        (value * 1000.0 + 0.1).to_bits(),
    )))
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    fn fields(light: BuildingLightRules) -> [i32; 5] {
        let [red, green, blue] = light.tint_units();
        [
            light.visibility_leptons(),
            light.intensity_units(),
            red,
            green,
            blue,
        ]
    }

    fn golden_fields(value: &serde_json::Value) -> [i32; 5] {
        std::array::from_fn(|i| value[i].as_i64().unwrap() as i32)
    }

}
