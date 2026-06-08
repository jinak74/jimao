use crate::rules::ini_parser::IniFile;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionFlashGlobals {
    pub duration_frames: i32,
}

impl SelectionFlashGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        let _phobos = crate::rules::ares_switch::not_ares_reads();
        Self {
            duration_frames: ini
                .section_or_empty("AudioVisual")
                .read_ares_int("SelectionFlashDuration", 0),
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn a_missing_key_or_section_stays_at_the_zero_default() {
        assert_eq!(
            SelectionFlashGlobals::from_ini(&IniFile::from_str("[General]\n")),
            SelectionFlashGlobals::default()
        );
        assert_eq!(
            SelectionFlashGlobals::from_ini(&IniFile::from_str(
                "[AudioVisual]\nSelectionFlashDuration=\n"
            )),
            SelectionFlashGlobals::default()
        );
    }

    #[test]
    fn the_duration_is_read_from_audiovisual_without_a_clamp() {
        let ini = IniFile::from_str("[AudioVisual]\nSelectionFlashDuration=12\n");
        assert_eq!(SelectionFlashGlobals::from_ini(&ini).duration_frames, 12);

        let negative = IniFile::from_str("[AudioVisual]\nSelectionFlashDuration=-3\n");
        assert_eq!(
            SelectionFlashGlobals::from_ini(&negative).duration_frames,
            -3
        );

        let dollar = IniFile::from_str("[AudioVisual]\nSelectionFlashDuration=$10\n");
        assert_eq!(SelectionFlashGlobals::from_ini(&dollar).duration_frames, 10);
    }
}
