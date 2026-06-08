#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AresCountryPresentation {

    pub flag: Option<String>,

    pub status: Option<String>,

    pub taunt: Option<String>,

    pub observer_background: Option<String>,

    pub observer_flag: Option<String>,

    pub observer_flag_alt_palette: bool,

    pub list_index: i32,

    pub random_weight: i32,

    pub ai_random_weight: Option<i32>,
}

impl Default for AresCountryPresentation {
    fn default() -> Self {
        Self::for_country_id("")
    }
}

impl AresCountryPresentation {

    pub(crate) fn for_country_id(id: &str) -> Self {
        let row = crate::rules::country_loading::stock_country_by_id(id);
        let [flag, status, taunt] = row.map_or(
            [
                crate::rules::ruleset::STOCK_UNKNOWN_INSIGNIA,
                "GUI:Unknown",
                "taunts\\tauam%02i.wav",
            ],
            |row| row.presentation(),
        );
        let observer = row.map(|row| row.observer());
        Self {
            flag: Some(flag.to_owned()),
            status: Some(status.to_owned()),
            taunt: Some(taunt.to_owned()),
            observer_background: observer.map(|(background, _, _)| background.to_owned()),
            observer_flag: observer.map(|(_, flag, _)| flag.to_owned()),
            observer_flag_alt_palette: observer.is_some_and(|(_, _, alt)| alt),
            list_index: 100,
            random_weight: 1,
            ai_random_weight: None,
        }
    }

    pub(crate) fn ai_weight(&self) -> i32 {
        self.ai_random_weight.unwrap_or(self.random_weight)
    }

    pub(crate) fn read_primary(&mut self, section: &crate::rules::ini_parser::IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        use crate::rules::ini_parser::is_native_none_type_name;
        use crate::rules::ini_value::truncate_native_bytes;
        if let Some(flag) = section.read_ares_pcx_filename("File.Flag") {
            self.flag = (!is_native_none_type_name(&flag)).then_some(flag);
        }
        for (key, target) in [
            ("File.ObserverFlag", &mut self.observer_flag),
            ("File.ObserverBackground", &mut self.observer_background),
            ("File.Taunt", &mut self.taunt),
        ] {
            if let Some(value) = section.read_name(key, 0x800) {
                *target = (!is_native_none_type_name(value))
                    .then(|| truncate_native_bytes(value, 0x1f).to_owned());
            }
        }
        if let Some(value) = section.read_name("MenuText.Status", 0x800) {
            self.status = Some(truncate_native_bytes(value, 0x1f).to_owned());
        }
        self.observer_flag_alt_palette = section.read_ares_bool(
            "File.ObserverFlagAltPalette",
            self.observer_flag_alt_palette,
        );
    }

    pub(crate) fn read_common(&mut self, section: &crate::rules::ini_parser::IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.random_weight = section.read_ares_int("RandomSelectionWeight", self.random_weight);
        self.ai_random_weight =
            section.read_ares_nullable_int("AIRandomSelectionWeight", self.ai_random_weight);
        self.list_index = section.read_ares_int("ListIndex", self.list_index);
    }

    pub(crate) fn inherit_from(&mut self, parent: &Self) {
        self.flag = parent.flag.clone();
        self.status = parent.status.clone();
        self.taunt = parent.taunt.clone();
        self.observer_background = parent.observer_background.clone();
        self.observer_flag = parent.observer_flag.clone();
        self.observer_flag_alt_palette = parent.observer_flag_alt_palette;
        self.list_index = parent.list_index.wrapping_add(1);
        self.random_weight = parent.random_weight;
    }
}
