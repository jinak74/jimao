use crate::rules::ini_parser::IniFile;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PowerPlantEnhancerGlobals {

    pub show_range: bool,
}

impl Default for PowerPlantEnhancerGlobals {
    fn default() -> Self {
        Self { show_range: true }
    }
}

impl PowerPlantEnhancerGlobals {
    pub(crate) fn from_ini(ini: &IniFile) -> Self {
        Self {
            show_range: ini
                .section_or_empty("AudioVisual")
                .read_bool("ShowPowerPlantEnhancerRange", true),
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn the_global_switch_defaults_on_and_reads_audiovisual() {
        assert_eq!(
            PowerPlantEnhancerGlobals::from_ini(&IniFile::from_str("[General]\n")),
            PowerPlantEnhancerGlobals::default()
        );
        let off = IniFile::from_str("[AudioVisual]\nShowPowerPlantEnhancerRange=no\n");
        assert!(!PowerPlantEnhancerGlobals::from_ini(&off).show_range);
        let on = IniFile::from_str("[AudioVisual]\nShowPowerPlantEnhancerRange=yes\n");
        assert!(PowerPlantEnhancerGlobals::from_ini(&on).show_range);
    }
}
