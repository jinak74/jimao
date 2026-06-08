use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::truncate_native_bytes;

const READ_BUFFER: usize = 0x800;

const BATTLE_LEN: usize = 0x17;
const TEXT_LEN: usize = 0x1F;

struct CampaignDefault {
    subline: &'static str,
    palette: &'static str,
    image: &'static str,
    battle: &'static str,
}

const DEFAULTS: [CampaignDefault; 4] = [
    CampaignDefault {
        subline: "STT:AlliedCampaignIcon",
        palette: "FSALG.PAL",
        image: "FSALG.SHP",
        battle: "ALL1",
    },
    CampaignDefault {
        subline: "STT:SovietCampaignIcon",
        palette: "FSSLG.PAL",
        image: "FSSLG.SHP",
        battle: "SOV1",
    },
    CampaignDefault {
        subline: "STT:CampaignAnimTutorial",
        palette: "FSBCLG.PAL",
        image: "",
        battle: "TUT1",
    },
    CampaignDefault {
        subline: "",
        palette: "",
        image: "",
        battle: "",
    },
];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CampaignButton {
    battle: String,
    image: String,
    palette: String,
    subline: String,
    tooltip: String,
    valid: bool,
}

impl CampaignButton {

    fn read(
        section: &IniSection,
        number: usize,
        defaults: &CampaignDefault,
        image_loads: &impl Fn(&str) -> bool,
    ) -> Self {
        let name = format!("Campaign{number}");
        let read = |key: &str, default: &str| section.read_string(key, default, READ_BUFFER);
        let battle = truncate_native_bytes(&read(&name, defaults.battle), BATTLE_LEN).to_owned();
        let image = read(&format!("{name}.Image"), defaults.image);

        let palette = read(&format!("{name}.Palette"), defaults.palette);
        let subline = truncate_native_bytes(
            &read(&format!("{name}.Subline"), defaults.subline),
            TEXT_LEN,
        )
        .to_owned();

        let tooltip =
            truncate_native_bytes(&read(&format!("{name}.Tooltip"), &subline), TEXT_LEN).to_owned();

        let valid = !image.is_empty()
            && image_loads(&image)
            && !battle.is_empty()
            && !battle.eq_ignore_ascii_case("no");
        Self {
            battle,
            image,
            palette,
            subline,
            tooltip,
            valid,
        }
    }

    pub fn battle(&self) -> &str {
        &self.battle
    }

    pub fn image(&self) -> &str {
        &self.image
    }

    pub fn palette(&self) -> &str {
        &self.palette
    }

    pub fn subline(&self) -> &str {
        &self.subline
    }

    pub fn tooltip(&self) -> &str {
        &self.tooltip
    }

    pub fn valid(&self) -> bool {
        self.valid
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CampaignMenuSettings {

    pub buttons: CampaignButtons,

    pub list: CampaignListSettings,
}

impl CampaignMenuSettings {

    pub fn from_uimd_bytes(bytes: Option<&[u8]>, image_loads: impl Fn(&str) -> bool) -> Self {
        let ini = bytes
            .map(IniFile::from_bytes)
            .transpose()
            .unwrap_or_else(|error| {
                log::warn!("Could not parse UIMD.INI for the campaign menu: {error}");
                None
            });
        let section = match &ini {
            Some(ini) => ini.section_or_empty("UISettings"),
            None => IniSection::empty(),
        };
        Self {
            list: CampaignListSettings::from_section(section),
            buttons: CampaignButtons::from_section(section, image_loads),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampaignListSettings {
    list: bool,
    show_debug: bool,
    show_summary: bool,
    size: i32,
}

impl Default for CampaignListSettings {

    fn default() -> Self {
        Self {
            list: false,
            show_debug: false,
            show_summary: true,
            size: -1,
        }
    }
}

impl CampaignListSettings {
    pub fn from_section(section: &IniSection) -> Self {
        let defaults = Self::default();
        Self {
            list: section.read_bool("CampaignList", defaults.list),
            show_debug: section.read_bool("ShowDebugCampaigns", defaults.show_debug),
            show_summary: section.read_bool("ShowSummary", defaults.show_summary),
            size: section.read_int("CampaignListSize", defaults.size),
        }
    }

    pub fn list(&self) -> bool {
        self.list
    }

    pub fn show_debug(&self) -> bool {
        self.show_debug
    }

    pub fn show_summary(&self) -> bool {
        self.show_summary
    }

    pub fn rows(&self) -> i32 {
        let size = if self.size < 0 { 7 } else { self.size };
        size.clamp(3, if self.show_summary { 14 } else { 18 })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CampaignButtons([CampaignButton; 4]);

impl CampaignButtons {
    pub fn from_section(section: &IniSection, image_loads: impl Fn(&str) -> bool) -> Self {
        Self(std::array::from_fn(|index| {
            CampaignButton::read(section, index + 1, &DEFAULTS[index], &image_loads)
        }))
    }

    pub fn button(&self, index: usize) -> Option<&CampaignButton> {
        self.0.get(index)
    }

    pub fn valid(&self) -> [bool; 4] {
        self.0.each_ref().map(CampaignButton::valid)
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn a_configured_third_campaign_is_valid_and_the_defaults_keep_allied_and_soviet() {
        let uimd = b"[UISettings]\n\
            Campaign3=YURI1\n\
            Campaign3.Image=FSYLG.SHP\n\
            Campaign3.Subline=STT:YuriCampaignIcon_TooLongForTheField\n\
            Campaign4.Image=FSALG.SHP\n";
        let shipped = |name: &str| ["FSALG.SHP", "FSSLG.SHP", "FSYLG.SHP"].contains(&name);
        let buttons = CampaignMenuSettings::from_uimd_bytes(Some(uimd), shipped).buttons;
        assert_eq!(
            buttons.valid(),
            [true, true, true, false],
            "no Battle for 4"
        );
        let allied = buttons.button(0).unwrap();
        assert_eq!(
            (allied.battle(), allied.image(), allied.palette()),
            ("ALL1", "FSALG.SHP", "FSALG.PAL")
        );
        assert_eq!(allied.tooltip(), "STT:AlliedCampaignIcon");
        let third = buttons.button(2).unwrap();
        assert_eq!(third.battle(), "YURI1");

        assert_eq!(third.subline(), "STT:YuriCampaignIcon_TooLongFor");
        assert_eq!(third.tooltip(), third.subline());
        assert_eq!(third.palette(), "FSBCLG.PAL");

        let missing =
            CampaignMenuSettings::from_uimd_bytes(Some(uimd), |name| name != "FSYLG.SHP").buttons;
        assert_eq!(
            missing.valid(),
            [true, true, false, false],
            "image not shipped"
        );
        let without_file = CampaignMenuSettings::from_uimd_bytes(None, |_| true).buttons;
        assert_eq!(without_file.valid(), [true, true, false, false]);
    }

    #[test]
    fn the_list_keys_switch_the_list_on_and_its_size_is_clamped() {
        let read = |text: &str| {
            CampaignMenuSettings::from_uimd_bytes(Some(text.as_bytes()), |_| true).list
        };
        let defaults = read("[UISettings]\nQuickExit=yes\n");
        assert!(!defaults.list() && !defaults.show_debug() && defaults.show_summary());
        assert_eq!(defaults.rows(), 7, "an unset size shows 7 rows");
        let list = read(
            "[UISettings]\nCampaignList=yes\nShowDebugCampaigns=true\n\
             ShowSummary=no\nCampaignListSize=30\n",
        );
        assert!(list.list() && list.show_debug() && !list.show_summary());
        assert_eq!(list.rows(), 18, "18 rows at most without the summary");
        assert_eq!(read("[UISettings]\nCampaignListSize=30\n").rows(), 14);
        assert_eq!(read("[UISettings]\nCampaignListSize=1\n").rows(), 3);
    }
}
