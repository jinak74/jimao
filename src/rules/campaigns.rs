use crate::rules::ini_parser::{IniFile, IniSection, is_native_none_type_name};
use crate::rules::ini_value::truncate_native_bytes;
use crate::rules::movies::MovieRegistry;
use crate::rules::native_processing::abstract_type_stored_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignDefinition {
    id: String,
    cd: i32,
    scenario: String,
    final_movie: i32,
    enabled: bool,
    description: Description,

    hover_sound: Option<String>,

    debug_only: bool,

    summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Description {

    #[default]
    Empty,

    Label(String),

    Text(String),
}

impl Description {

    fn read(section: &IniSection) -> Self {
        let debug_only = section.read_bool("DebugOnly", false);
        let value = section.read_string("Description", "", 0x400);
        if debug_only {
            Self::Text(format!("{value} - for debug/testing"))
        } else {
            Self::Label(value)
        }
    }
}

impl CampaignDefinition {
    fn new(incoming_id: &str) -> Self {

        Self {
            id: abstract_type_stored_id(incoming_id),
            cd: -1,
            scenario: String::new(),
            final_movie: -1,
            enabled: true,
            description: Description::Empty,
            hover_sound: None,
            debug_only: false,
            summary: String::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn cd(&self) -> i32 {
        self.cd
    }

    pub fn scenario(&self) -> &str {
        &self.scenario
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn final_movie(&self) -> i32 {
        self.final_movie
    }

    pub fn description(&self, lookup: impl FnOnce(&str) -> String) -> String {
        let text = match &self.description {
            Description::Empty => return String::new(),
            Description::Label(label) => lookup(label),
            Description::Text(text) => text.clone(),
        };
        let mut units = 0;
        text.chars()
            .take_while(|character| {
                units += character.len_utf16();
                units <= 0x7F
            })
            .collect()
    }

    pub fn hover_sound(&self) -> &str {
        self.hover_sound.as_deref().unwrap_or_default()
    }

    pub fn debug_only(&self) -> bool {
        self.debug_only
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    fn read_ares_extension(&mut self, section: &IniSection) {

        self.debug_only = section.read_ares_bool("DebugOnly", self.debug_only);
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_ares_hover_sound(section);

        if let Some(label) = section.read_name("Summary", 0x800) {
            self.summary = truncate_native_bytes(label, 0x1F).to_owned();
        }
    }

    fn read_ares_hover_sound(&mut self, section: &IniSection) {
        let id = &self.id;
        let sound = self.hover_sound.get_or_insert_with(|| {
            [
                ("ALL1", "AlliedCampaignSelect"),
                ("SOV1", "SovietCampaignSelect"),
                ("TUT1", "BootCampSelect"),
            ]
            .into_iter()
            .find(|(campaign, _)| id.eq_ignore_ascii_case(campaign))
            .map_or_else(String::new, |(_, sound)| sound.to_owned())
        });
        if let Some(value) = section.read_name("HoverSound", 0x20) {
            *sound = if is_native_none_type_name(value) {
                String::new()
            } else {
                value.to_owned()
            };
        }
    }
}

#[derive(Debug, Default)]
pub struct CampaignRegistry {
    entries: Vec<CampaignDefinition>,
    client_catalog: bool,
}

impl CampaignRegistry {

    pub fn from_client(
        missions: &[crate::assets::client_install::ClientCampaign],
        movies: &MovieRegistry,
    ) -> Self {
        Self {
            entries: missions
                .iter()
                .map(|mission| CampaignDefinition {
                    id: mission.id.clone(),
                    cd: mission.cd,
                    scenario: mission.scenario.clone(),
                    final_movie: movies.find_index(&mission.final_movie),
                    enabled: mission.enabled,
                    description: Description::Empty,
                    hover_sound: None,
                    debug_only: false,
                    summary: String::new(),
                })
                .collect(),
            client_catalog: true,
        }
    }

    pub fn is_client_catalog(&self) -> bool {
        self.client_catalog
    }

    pub fn apply_ini(&mut self, ini: &IniFile, movies: &MovieRegistry) {
        let Some(list) = ini.section("Battles") else {
            return;
        };
        for key in list.keys() {
            let incoming = list.read_string(key, "", 32);
            let index = self.find_index(&incoming).unwrap_or_else(|| {
                let index = self.entries.len();
                self.entries.push(CampaignDefinition::new(&incoming));
                index
            });
            let entry = &mut self.entries[index];

            let Some(section) = ini.section(&entry.id) else {
                continue;
            };
            entry.cd = section.read_int("CD", entry.cd);
            entry.final_movie = section.read_movie("FinalMovie", entry.final_movie, movies);
            entry.scenario = section.read_string("Scenario", &entry.scenario, 512);
            entry.scenario.make_ascii_uppercase();

            entry.read_ares_extension(section);
            entry.description = Description::read(section);
        }
    }

    pub fn find_index(&self, incoming: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.id.eq_ignore_ascii_case(incoming))
    }

    pub fn get(&self, index: usize) -> Option<&CampaignDefinition> {
        self.entries.get(index)
    }

    pub fn iter(&self) -> impl Iterator<Item = &CampaignDefinition> {
        self.entries.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn ares_hover_sounds_start_from_the_id_and_follow_the_section() {

        let ini = IniFile::from_str(
            "[Battles]\n1=ALL1\n2=sov1\n3=YURI1\n4=TUT1\n5=NOBODY\n\
             [ALL1]\nScenario=ALL01SMD.MAP\n[sov1]\nHoverSound=none\n\
             [YURI1]\nHoverSound=YuriCampaignSelect\n[TUT1]\nCD=1\nHoverSound=\n",
        );
        let mut campaigns = CampaignRegistry::default();
        campaigns.apply_ini(&ini, &MovieRegistry::default());
        let sound = |id| {
            campaigns
                .get(campaigns.find_index(id).unwrap())
                .unwrap()
                .hover_sound()
        };
        assert_eq!(sound("ALL1"), "AlliedCampaignSelect");
        assert_eq!(sound("SOV1"), "", "none clears the ID's sound");
        assert_eq!(sound("YURI1"), "YuriCampaignSelect");
        assert_eq!(sound("TUT1"), "BootCampSelect", "an empty value keeps it");
        assert_eq!(sound("NOBODY"), "", "no section, no extension load");
    }

    #[test]
    fn the_campaign_list_reads_debug_only_summaries_and_descriptions() {
        let summary = "Name:AlliedCampaignSummary_TooLong";
        let ini = IniFile::from_str(&format!(
            "[Battles]\n1=ALL1\n2=TEST1\n3=NOBODY\n\
             [ALL1]\nDescription=Name:All1\nSummary={summary}\n\
             [TEST1]\nDebugOnly=yes\nDescription=Test map\n"
        ));
        let mut campaigns = CampaignRegistry::default();
        campaigns.apply_ini(&ini, &MovieRegistry::default());
        let get = |campaigns: &CampaignRegistry, id| {
            campaigns
                .get(campaigns.find_index(id).unwrap())
                .unwrap()
                .clone()
        };
        let label = |label: &str| format!("<{label}>");
        let allied = get(&campaigns, "ALL1");
        assert!(!allied.debug_only());
        assert_eq!(allied.summary(), &summary[..31], "FixedString<0x20>");
        assert_eq!(allied.description(label), "<Name:All1>");
        let test = get(&campaigns, "TEST1");
        assert!(test.debug_only());
        assert_eq!(test.summary(), "");
        assert_eq!(test.description(label), "Test map - for debug/testing");
        assert_eq!(
            get(&campaigns, "NOBODY").description(label),
            "",
            "ctor text"
        );

        campaigns.apply_ini(
            &IniFile::from_str("[Battles]\n1=TEST1\n[TEST1]\nCD=1\n"),
            &MovieRegistry::default(),
        );
        let test = get(&campaigns, "TEST1");
        assert!(test.debug_only());
        assert_eq!(test.description(label), "<>");
    }
}
