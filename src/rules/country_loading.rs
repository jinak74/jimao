#[derive(Debug, Clone, Copy)]
pub struct CountryLoadingDefaults {
    id: &'static str,
    token: &'static str,
    palette: &'static str,
    name: &'static str,
    special: &'static str,
    brief: &'static str,
    flag: &'static str,
    status: &'static str,
    taunt: &'static str,
    observer_background: &'static str,
    observer_flag: &'static str,
    observer_alt_palette: bool,
}

impl CountryLoadingDefaults {
    pub fn art(&self) -> (&'static str, &'static str) {
        (self.token, self.palette)
    }
    pub fn labels(&self) -> [&'static str; 3] {
        [self.name, self.special, self.brief]
    }

    pub fn presentation(&self) -> [&'static str; 3] {
        [self.flag, self.status, self.taunt]
    }

    pub fn observer(&self) -> (&'static str, &'static str, bool) {
        (
            self.observer_background,
            self.observer_flag,
            self.observer_alt_palette,
        )
    }
}

const fn row(
    id: &'static str,
    [token, palette]: [&'static str; 2],
    [name, special, brief]: [&'static str; 3],
    [flag, status, taunt]: [&'static str; 3],
    (observer_background, observer_flag, observer_alt_palette): (&'static str, &'static str, bool),
) -> CountryLoadingDefaults {
    CountryLoadingDefaults {
        id,
        token,
        palette,
        name,
        special,
        brief,
        flag,
        status,
        taunt,
        observer_background,
        observer_flag,
        observer_alt_palette,
    }
}

const STOCK: [CountryLoadingDefaults; 10] = [
    row(
        "Americans",
        ["ustates", "MPLSU.PAL"],
        ["Name:Americans", "Name:Para", "LoadBrief:USA"],
        ["usai.pcx", "STT:PlayerSideAmerica", "taunts\\tauam%02i.wav"],
        ("obsalli.shp", "usai.shp", false),
    ),
    row(
        "Alliance",
        ["korea", "MPLSK.PAL"],
        ["Name:Alliance", "Name:BEAGLE", "LoadBrief:Korea"],
        ["japi.pcx", "STT:PlayerSideKorea", "taunts\\tauko%02i.wav"],
        ("obsalli.shp", "japi.shp", false),
    ),
    row(
        "French",
        ["france", "MPLSF.PAL"],
        ["Name:French", "Name:GTGCAN", "LoadBrief:French"],
        ["frai.pcx", "STT:PlayerSideFrance", "taunts\\taufr%02i.wav"],
        ("obsalli.shp", "frai.shp", false),
    ),
    row(
        "Germans",
        ["germany", "MPLSG.PAL"],
        ["Name:Germans", "Name:TNKD", "LoadBrief:Germans"],
        ["geri.pcx", "STT:PlayerSideGermany", "taunts\\tauge%02i.wav"],
        ("obsalli.shp", "geri.shp", false),
    ),
    row(
        "British",
        ["ukingdom", "MPLSUK.PAL"],
        ["Name:British", "Name:SNIPE", "LoadBrief:British"],
        ["gbri.pcx", "STT:PlayerSideBritain", "taunts\\taubr%02i.wav"],
        ("obsalli.shp", "gbri.shp", false),
    ),
    row(
        "Africans",
        ["libya", "MPLSL.PAL"],
        ["Name:Africans", "Name:DTRUCK", "LoadBrief:Lybia"],
        ["djbi.pcx", "STT:PlayerSideLibya", "taunts\\tauli%02i.wav"],
        ("obssovi.shp", "djbi.shp", false),
    ),
    row(
        "Arabs",
        ["iraq", "MPLSI.PAL"],
        ["Name:Arabs", "Name:DESO", "LoadBrief:Iraq"],
        ["arbi.pcx", "STT:PlayerSideIraq", "taunts\\tauir%02i.wav"],
        ("obssovi.shp", "arbi.shp", false),
    ),
    row(
        "Confederation",
        ["cuba", "MPLSC.PAL"],
        ["Name:Confederation", "Name:TERROR", "LoadBrief:Cuba"],
        ["lati.pcx", "STT:PlayerSideCuba", "taunts\\taucu%02i.wav"],
        ("obssovi.shp", "lati.shp", false),
    ),
    row(
        "Russians",
        ["russia", "MPLSR.PAL"],
        ["Name:Russians", "Name:TTNK", "LoadBrief:Russia"],
        ["rusi.pcx", "STT:PlayerSideRussia", "taunts\\tauru%02i.wav"],
        ("obssovi.shp", "rusi.shp", false),
    ),
    row(
        "YuriCountry",
        ["yuri", "MPYLS.PAL"],
        ["Name:YuriCountry", "Name:YURI", "LoadBrief:YuriCountry"],
        [
            "yrii.pcx",
            "STT:PlayerSideYuriCountry",
            "taunts\\tauyu%02i.wav",
        ],
        ("obsyuri.shp", "yrii.shp", true),
    ),
];

pub fn stock_country_loading(index: usize) -> Option<&'static CountryLoadingDefaults> {
    STOCK.get(index)
}

pub(crate) fn stock_country_by_id(id: &str) -> Option<&'static CountryLoadingDefaults> {
    STOCK.iter().find(|entry| entry.id.eq_ignore_ascii_case(id))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AresCountryLoading {
    file: String,
    palette: String,
    name: String,
    special: String,
    brief: String,
    color: i32,
}

impl Default for AresCountryLoading {
    fn default() -> Self {
        Self::for_country_id("")
    }
}

impl AresCountryLoading {

    pub(crate) fn for_country_id(id: &str) -> Self {
        let defaults = stock_country_by_id(id);
        Self {
            file: format!("ls%s{}.shp", defaults.map_or("obs", |entry| entry.token)),
            palette: defaults
                .map_or("MPLSOBS.PAL", |entry| entry.palette)
                .to_ascii_lowercase(),
            name: defaults.map_or("GUI:Unknown", |entry| entry.name).into(),
            special: defaults.map_or("GUI:Unknown", |entry| entry.special).into(),
            brief: defaults.map_or("GUI:Unknown", |entry| entry.brief).into(),
            color: -1,
        }
    }

    pub fn files(&self) -> (&str, &str) {
        (&self.file, &self.palette)
    }
    pub fn labels(&self) -> [&str; 3] {
        [&self.name, &self.special, &self.brief]
    }
    pub fn color_index(&self) -> i32 {
        self.color
    }

    pub fn background_file(&self, narrow: bool) -> Option<String> {
        let mut result = String::with_capacity(self.file.len() + 3);
        let mut chars = self.file.chars();
        let mut used_width = false;
        while let Some(ch) = chars.next() {
            if ch != '%' {
                result.push(ch);
                continue;
            }
            match chars.next()? {
                '%' => result.push('%'),
                's' if !used_width => {
                    result.push_str(if narrow { "640" } else { "800" });
                    used_width = true;
                }
                _ => return None,
            }
        }
        Some(result)
    }

    pub(crate) fn read_primary(&mut self, section: &crate::rules::ini_parser::IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        for (key, field, file) in [
            ("File.LoadScreen", &mut self.file, true),
            ("File.LoadScreenPAL", &mut self.palette, true),
            ("LoadScreenText.Name", &mut self.name, false),
            ("LoadScreenText.SpecialName", &mut self.special, false),
            ("LoadScreenText.Brief", &mut self.brief, false),
        ] {
            if let Some(value) = section.read_name(key, 2048) {
                *field = if file && crate::rules::ini_parser::is_native_none_type_name(value) {
                    String::new()
                } else {
                    value.chars().take(31).collect()
                };
            }
        }
    }

    pub(crate) fn read_color(
        &mut self,
        section: &crate::rules::ini_parser::IniSection,
        find: impl Fn(&str) -> Option<i32>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.color = section.read_ares_color_scheme_index("LoadScreenText.Color", self.color, find);
    }

    pub(crate) fn initialize_color(&mut self, side: i32, find: impl Fn(&str) -> Option<i32>) {
        let index = match side {
            0 => find("AlliedLoad"),
            1 => find("SovietLoad"),
            2 => find("YuriLoad").or_else(|| find("Purple")),
            _ => return,
        };

        self.color = index.unwrap_or(-1);
    }
}
