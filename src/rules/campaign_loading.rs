use crate::rules::ini_parser::IniFile;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CampaignScenarioNames {
    name: Vec<u16>,
    ui_name: String,
    save_title: Vec<u16>,
}

impl CampaignScenarioNames {

    pub fn apply_ini(
        &mut self,
        ini: &IniFile,
        filename: &str,
        csf: &crate::assets::csf_file::CsfFile,
    ) {
        self.name.clear();
        self.ui_name.clear();
        let Some(section) = ini.section(filename) else {
            return;
        };
        self.name = section.read_comma_hex_utf16("Name", &[], 45);
        if section.is_present("UIName") {
            self.ui_name = section.read_string("UIName", "", 32);
        }
        if self.ui_name.is_empty() {
            return;
        }

        self.name = csf
            .text(&self.ui_name)
            .encode_utf16()
            .take_while(|&unit| unit != 0)
            .take(44)
            .collect();
        self.save_title = csf
            .text(&format!("{}Sav", self.ui_name))
            .encode_utf16()
            .take_while(|&unit| unit != 0)
            .take(44)
            .collect();
        if self
            .save_title
            .starts_with(&[77, 73, 83, 83, 73, 78, 71, 58])
        {
            self.save_title.clone_from(&self.name);
        }
    }

    pub fn name_units(&self) -> &[u16] {
        &self.name
    }

    pub fn ui_name(&self) -> &str {
        &self.ui_name
    }

    pub fn save_title_units(&self) -> &[u16] {
        &self.save_title
    }

    pub fn save_title(&self) -> String {
        String::from_utf16_lossy(&self.save_title)
    }
}

pub fn restate_briefing_key(ini: &IniFile, filename: &str) -> String {
    match ini
        .section(filename)
        .filter(|section| section.is_present("Briefing"))
    {
        Some(section) => section.read_string("Briefing", "", 0x100),
        None => "Brief:Error".to_owned(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CampaignLoadingMetadata {
    load_message_key: String,
    load_briefing_key: String,
    brief_location_640: [i32; 2],
    brief_location_800: [i32; 2],
    background_name_640: String,
    background_name_800: String,
    background_palette_name: String,

    load_text_color: String,
}

impl CampaignLoadingMetadata {
    #[cfg(any(test, feature = "test-support"))]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_ini(&mut self, ini: &IniFile, filename: &str) {
        self.load_message_key.clear();
        self.load_briefing_key.clear();
        self.background_name_640.clear();
        self.background_name_800.clear();
        self.background_palette_name.clear();

        {
            let _ares = crate::rules::ares_switch::ares_reads();
            let prefix = |name: &str| {
                filename
                    .get(..3)
                    .is_some_and(|head| head.eq_ignore_ascii_case(name))
            };
            let default = if prefix("SOV") {
                "SovietLoad"
            } else if prefix("YUR") {
                "YuriLoad"
            } else if prefix("TUT") {
                "LightGrey"
            } else {
                "AlliedLoad"
            };
            self.load_text_color = ini.section(filename).map_or_else(
                || default.to_owned(),
                |section| section.read_string("LoadScreenText.Color", default, 0x800),
            );
        }

        let Some(section) = ini.section(filename) else {
            return;
        };
        if section.is_present("LSLoadMessage") {
            self.load_message_key = section.read_string("LSLoadMessage", "", 31);
        }
        if section.is_present("LSLoadBriefing") {
            self.load_briefing_key = section.read_string("LSLoadBriefing", "", 31);
        }
        if section.is_present("LS640BriefLocX") {
            self.brief_location_640[0] =
                section.read_int("LS640BriefLocX", self.brief_location_640[0]);
        }
        if section.is_present("LS640BriefLocY") {
            self.brief_location_640[1] =
                section.read_int("LS640BriefLocY", self.brief_location_640[1]);
        }
        if section.is_present("LS800BriefLocX") {
            self.brief_location_800[0] =
                section.read_int("LS800BriefLocX", self.brief_location_800[0]);
        }
        if section.is_present("LS800BriefLocY") {
            self.brief_location_800[1] =
                section.read_int("LS800BriefLocY", self.brief_location_800[1]);
        }
        if section.is_present("LS640BkgdName") {
            self.background_name_640 = section.read_string("LS640BkgdName", "", 64);
        }
        if section.is_present("LS800BkgdName") {
            self.background_name_800 = section.read_string("LS800BkgdName", "", 64);
        }
        if section.is_present("LS800BkgdPal") {
            self.background_palette_name = section.read_string("LS800BkgdPal", "", 64);
        }
    }

    pub fn load_message_key(&self) -> &str {
        &self.load_message_key
    }

    pub fn load_briefing_key(&self) -> &str {
        &self.load_briefing_key
    }

    pub const fn brief_location_640(&self) -> [i32; 2] {
        self.brief_location_640
    }

    pub const fn brief_location_800(&self) -> [i32; 2] {
        self.brief_location_800
    }

    pub fn background_name_640(&self) -> &str {
        &self.background_name_640
    }

    pub fn background_name_800(&self) -> &str {
        &self.background_name_800
    }

    pub fn background_palette_name(&self) -> &str {
        &self.background_palette_name
    }

    pub fn load_text_color(&self) -> &str {
        &self.load_text_color
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::{CampaignLoadingMetadata, CampaignScenarioNames, restate_briefing_key};
    use crate::rules::ini_parser::IniFile;
    use serde_json::Value;

    #[test]
    fn campaign_mission_names_use_physical_mission_and_csf_inputs() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mission = IniFile::from_bytes(assets.get_ref("MISSIONMD.INI").unwrap()).unwrap();
        let csf =
            crate::assets::csf_file::CsfFile::from_bytes(assets.get_ref("ra2md.csf").unwrap())
                .unwrap();
        for (filename, expected) in [
            ("ALL01UMD.MAP", "Allied 01 - Time Lapse"),
            ("ALL02UMD.MAP", "Allied 02 - Hollywood and Vain"),
            ("SOV01UMD.MAP", "Soviet 01 - Time Shift"),
        ] {
            let mut names = CampaignScenarioNames::default();
            names.apply_ini(&mission, filename, &csf);
            assert_eq!(names.save_title(), expected);
        }
    }

    fn assert_fields(metadata: &CampaignLoadingMetadata, row: &Value) {
        for (key, actual) in [
            ("LSLoadMessage", metadata.load_message_key()),
            ("LSLoadBriefing", metadata.load_briefing_key()),
            ("LS640BkgdName", metadata.background_name_640()),
            ("LS800BkgdName", metadata.background_name_800()),
            ("LS800BkgdPal", metadata.background_palette_name()),
        ] {
            assert_eq!(actual, row["strings"][key].as_str().unwrap(), "{key}");
        }
        let narrow = metadata.brief_location_640();
        let wide = metadata.brief_location_800();
        for (key, actual) in [
            ("LS640BriefLocX", narrow[0]),
            ("LS640BriefLocY", narrow[1]),
            ("LS800BriefLocX", wide[0]),
            ("LS800BriefLocY", wide[1]),
        ] {
            assert_eq!(actual as i64, row["coords"][key].as_i64().unwrap(), "{key}");
        }
    }

    #[test]
    fn retail_restate_briefings_read_their_section_key_or_fall_back_to_the_error_key() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let bytes = assets.get_ref("MISSIONMD.INI").expect("retail MISSIONMD");
        let mission = IniFile::from_bytes(bytes).expect("retail MISSIONMD parses");
        assert_eq!(
            restate_briefing_key(&mission, "ALL01UMD.MAP"),
            "Brief:ALL01md"
        );
        assert_eq!(
            restate_briefing_key(&mission, "SOV07TMD.MAP"),
            "Brief:Sov07md"
        );
        assert_eq!(
            restate_briefing_key(&mission, "C1A01MD.MAP"),
            "NAME:COOPDESC11"
        );

        assert_eq!(restate_briefing_key(&mission, "XMP29U2.MAP"), "Brief:Error");
    }

    #[test]
    fn ares_campaign_load_text_color_defaults_by_the_scenario_prefix() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str("[sov01.map]\nLoadScreenText.Color=Gold\n");
        let color = |filename: &str| {
            let mut metadata = CampaignLoadingMetadata::default();
            metadata.apply_ini(&ini, filename);
            metadata.load_text_color().to_owned()
        };
        assert_eq!(color("sov01.map"), "Gold");
        assert_eq!(color("sov02.map"), "SovietLoad");
        assert_eq!(color("Yur01.map"), "YuriLoad");
        assert_eq!(color("TUT01.MAP"), "LightGrey");
        assert_eq!(color("all01.map"), "AlliedLoad");
    }
}
