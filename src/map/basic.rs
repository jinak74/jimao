#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use crate::assets::csf_file::CsfFile;
use crate::rules::ini_parser::IniFile;
use crate::util::native_string::decode_widened_utf8;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeDestroyabilityMode {

    CampaignOrEditor,

    SkirmishOrMultiplayer { bridge_destruction: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BasicSection {

    pub name: Option<String>,

    pub author: Option<String>,

    pub intro: Option<String>,

    pub briefing: Option<String>,

    pub action: Option<String>,

    pub win: Option<String>,

    pub lose: Option<String>,

    pub home_cell: Option<i32>,

    pub alt_home_cell: Option<i32>,

    pub theme: Option<String>,

    pub new_ini_format: Option<i32>,

    pub tiberium_growth_enabled: Option<bool>,

    pub ice_growth_enabled: Option<bool>,

    pub vein_growth_enabled: Option<bool>,

    pub tiberium_death_to_visceroid: Option<bool>,

    pub train_crate: Option<bool>,

    pub truck_crate: Option<bool>,

    pub free_radar: Option<bool>,

    pub fill_silos: Option<bool>,

    pub ignore_global_ai_triggers: Option<bool>,

    pub timer_inherit: Option<bool>,

    pub carry_over_money: Option<NativeF64Bits>,

    pub carry_over_cap: Option<i32>,

    pub skip_score: Option<bool>,

    pub end_of_game: Option<bool>,

    pub one_time_only: Option<bool>,

    pub skip_map_select: Option<bool>,

    pub next_scenario: Option<String>,
    pub alt_next_scenario: Option<String>,

    pub post_score: Option<String>,

    pub pre_map_select: Option<String>,
}

impl BasicSection {

    pub fn resolve_retained_destinations(&mut self, prior: &Self) {
        if self.next_scenario.is_none() {
            self.next_scenario.clone_from(&prior.next_scenario);
        }
        if self.alt_next_scenario.is_none() {
            self.alt_next_scenario.clone_from(&prior.alt_next_scenario);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpecialFlagsSection {

    pub mcv_deploy: Option<bool>,

    pub initial_veteran: Option<bool>,

    pub tiberium_grows: Option<bool>,

    pub tiberium_spreads: Option<bool>,

    pub destroyable_bridges: Option<bool>,

    pub inert: Option<bool>,

    pub fog_of_war: Option<bool>,

    pub harvester_immune: Option<bool>,
}

impl SpecialFlagsSection {

    pub fn resolve_campaign_defaults(&mut self, prior: Option<&Self>) {
        self.inert
            .get_or_insert(prior.and_then(|flags| flags.inert).unwrap_or(false));
        self.tiberium_grows.get_or_insert(
            prior
                .and_then(|flags| flags.tiberium_grows)
                .unwrap_or(false),
        );
        self.tiberium_spreads.get_or_insert(
            prior
                .and_then(|flags| flags.tiberium_spreads)
                .unwrap_or(true),
        );
        self.destroyable_bridges.get_or_insert(
            prior
                .and_then(|flags| flags.destroyable_bridges)
                .unwrap_or(true),
        );

        self.harvester_immune.get_or_insert(
            prior
                .and_then(|flags| flags.harvester_immune)
                .unwrap_or(false),
        );
    }

    pub fn effective_destroyable_bridges(&self, mode: BridgeDestroyabilityMode) -> bool {
        match mode {
            BridgeDestroyabilityMode::CampaignOrEditor => self.destroyable_bridges.unwrap_or(true),
            BridgeDestroyabilityMode::SkirmishOrMultiplayer { bridge_destruction } => {
                bridge_destruction
            }
        }
    }
}

pub fn parse_basic_section(ini: &IniFile) -> BasicSection {
    let Some(section) = ini.section("Basic") else {
        return BasicSection::default();
    };

    let map_text = |value: &str| decode_widened_utf8(value).into_owned();
    BasicSection {

        name: section.read_name("Name", 0x40).map(map_text),

        author: section.read_name("Author", 0x80).map(map_text),

        intro: section
            .is_present("Intro")
            .then(|| section.read_string("Intro", "", 128)),
        briefing: section
            .is_present("Brief")
            .then(|| section.read_string("Brief", "", 128)),
        action: section
            .is_present("Action")
            .then(|| section.read_string("Action", "", 128)),
        win: section
            .is_present("Win")
            .then(|| section.read_string("Win", "", 128)),
        lose: section
            .is_present("Lose")
            .then(|| section.read_string("Lose", "", 128)),

        home_cell: section
            .is_present("HomeCell")
            .then(|| section.read_int("HomeCell", 699)),
        alt_home_cell: section
            .is_present("AltHomeCell")
            .then(|| section.read_int("AltHomeCell", 699)),
        theme: section.read_name("Theme", 0x80).map(str::to_string),

        new_ini_format: section
            .is_present("NewINIFormat")
            .then(|| section.read_int("NewINIFormat", 0)),
        tiberium_growth_enabled: section.read_bool_value("TiberiumGrowthEnabled"),
        ice_growth_enabled: section.read_bool_value("IceGrowthEnabled"),
        vein_growth_enabled: section.read_bool_value("VeinGrowthEnabled"),
        tiberium_death_to_visceroid: section.read_bool_value("TiberiumDeathToVisceroid"),
        train_crate: section.read_bool_value("TrainCrate"),
        truck_crate: section.read_bool_value("TruckCrate"),
        free_radar: section.read_bool_value("FreeRadar"),
        fill_silos: section.read_bool_value("FillSilos"),

        ignore_global_ai_triggers: section.read_bool_value("IgnoreGlobalAITriggers"),
        timer_inherit: section.read_bool_value("TimerInherit"),
        carry_over_money: section.is_present("CarryOverMoney").then(|| {
            let value = section.read_double("CarryOverMoney", 0.0);
            NativeF64Bits::from_bits(if value >= 1.0 {
                NativeF64Bits::ONE.bits()
            } else {
                value.to_bits()
            })
        }),
        carry_over_cap: section
            .is_present("CarryOverCap")
            .then(|| section.read_int("CarryOverCap", 0)),

        skip_score: section.read_bool_value("SkipScore"),
        end_of_game: section.read_bool_value("EndOfGame"),
        one_time_only: section.read_bool_value("OneTimeOnly"),
        skip_map_select: section.read_bool_value("SkipMapSelect"),
        next_scenario: section
            .is_present("NextScenario")
            .then(|| section.read_string("NextScenario", "", 0x104)),
        alt_next_scenario: section
            .is_present("AltNextScenario")
            .then(|| section.read_string("AltNextScenario", "", 0x104)),
        post_score: section
            .is_present("PostScore")
            .then(|| section.read_string("PostScore", "", 128)),
        pre_map_select: section
            .is_present("PreMapSelect")
            .then(|| section.read_string("PreMapSelect", "", 128)),
    }
}

pub fn parse_special_flags_section(ini: &IniFile) -> SpecialFlagsSection {
    let Some(section) = ini.section("SpecialFlags") else {
        return SpecialFlagsSection::default();
    };

    SpecialFlagsSection {
        mcv_deploy: section.read_bool_value("MCVDeploy"),
        initial_veteran: section.read_bool_value("InitialVeteran"),
        tiberium_grows: section.read_bool_value("TiberiumGrows"),
        tiberium_spreads: section.read_bool_value("TiberiumSpreads"),
        destroyable_bridges: section.read_bool_value("DestroyableBridges"),
        inert: section.read_bool_value("Inert"),
        fog_of_war: section.read_bool_value("FogOfWar"),

        harvester_immune: section.read_bool_value("HarvesterImmune"),
    }
}

const MAX_BRIEFING_CHARS: usize = 2000;

pub fn briefing_text(map_bytes: &[u8]) -> Option<String> {
    briefing_text_with_csf(map_bytes, None)
}

pub fn briefing_text_with_csf(map_bytes: &[u8], csf: Option<&CsfFile>) -> Option<String> {
    let value = basic_briefing_value(map_bytes)?;
    let value = crate::util::native_string::widen_bytes(value);
    let value = decode_widened_utf8(&value);
    let value = if is_string_table_name(&value) {
        csf?.get(&value)?
    } else {
        &value
    };
    let mut text = String::new();
    let mut blank = false;
    for line in value.split(['@', '\n']) {
        let line: String = line
            .chars()
            .filter(|c| !c.is_control() || c.is_whitespace())
            .collect();
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() {
            blank = !text.is_empty();
            continue;
        }
        if !text.is_empty() {
            text.push_str(if blank { "\n\n" } else { "\n" });
        }
        blank = false;
        text.push_str(&words.join(" "));
    }
    let text: String = text.chars().take(MAX_BRIEFING_CHARS).collect();
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

fn basic_briefing_value(map_bytes: &[u8]) -> Option<&[u8]> {
    let mut in_basic = false;
    for line in map_bytes.split(|&byte| byte == b'\n') {
        let line = line.trim_ascii();
        if let Some(rest) = line.strip_prefix(b"[") {
            in_basic = rest
                .iter()
                .position(|&byte| byte == b']')
                .is_some_and(|end| rest[..end].trim_ascii().eq_ignore_ascii_case(b"Basic"));
            continue;
        }
        if !in_basic {
            continue;
        }
        let line = line.split(|&byte| byte == b';').next().unwrap_or_default();
        let Some(equals) = line.iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let value = line[equals + 1..].trim_ascii();
        if line[..equals]
            .trim_ascii()
            .eq_ignore_ascii_case(b"Briefing")
            && !value.is_empty()
        {
            return Some(value);
        }
    }
    None
}

fn is_string_table_name(value: &str) -> bool {
    let name = |part: &str| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    value
        .split_once(':')
        .is_some_and(|(category, label)| name(category) && name(label))
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn fresh_destination_reads_retain_missing_and_physical_empty_keys() {
        let prior = parse_basic_section(&IniFile::from_str(
            "[Basic]\nNextScenario=ALL02UMD.MAP\nAltNextScenario=ALL03UMD.MAP\nSkipScore=yes\n",
        ));
        let mut incoming = parse_basic_section(&IniFile::from_str(
            "[Basic]\nNextScenario=\nAltNextScenario=   \nSkipMapSelect=yes\n",
        ));
        incoming.resolve_retained_destinations(&prior);
        assert_eq!(incoming.next_scenario.as_deref(), Some("ALL02UMD.MAP"));
        assert_eq!(incoming.alt_next_scenario.as_deref(), Some("ALL03UMD.MAP"));
        assert_eq!(incoming.skip_score, None);
    }

    #[test]
    fn a_stored_empty_destination_clears_only_its_native_buffer() {
        let prior = parse_basic_section(&IniFile::from_str(
            "[Basic]\nNextScenario=ALL02UMD.MAP\nAltNextScenario=ALL03UMD.MAP\n",
        ));
        let mut section = crate::rules::ini_parser::IniSection::new("Basic".into());

        section.set("NextScenario", "");
        let ini = IniFile::from_sections_for_test([section]);
        let mut incoming = parse_basic_section(&ini);
        incoming.resolve_retained_destinations(&prior);
        assert_eq!(incoming.next_scenario.as_deref(), Some(""));
        assert_eq!(incoming.alt_next_scenario.as_deref(), Some("ALL03UMD.MAP"));
    }

    #[test]
    fn parse_basic_metadata() {
        let ini = IniFile::from_str(
            "[Basic]\nName=Mission One\nAuthor=Westwood\nIntro=TXT_M01INTRO\n\
             Brief=TXT_M01BRIEF\nTheme=BIGF226M\nNewINIFormat=4\n",
        );

        let basic = parse_basic_section(&ini);
        assert_eq!(basic.name.as_deref(), Some("Mission One"));
        assert_eq!(basic.author.as_deref(), Some("Westwood"));
        assert_eq!(basic.intro.as_deref(), Some("TXT_M01INTRO"));
        assert_eq!(basic.briefing.as_deref(), Some("TXT_M01BRIEF"));
        assert_eq!(basic.theme.as_deref(), Some("BIGF226M"));
        assert_eq!(basic.new_ini_format, Some(4));
    }

    #[test]
    fn campaign_skip_score_is_optional_basic_reader_input() {
        assert_eq!(
            parse_basic_section(&IniFile::from_str("[Basic]\nSkipScore=yes\n")).skip_score,
            Some(true)
        );
        assert_eq!(
            parse_basic_section(&IniFile::from_str("[Basic]\nSkipScore=no\n")).skip_score,
            Some(false)
        );
        assert_eq!(
            parse_basic_section(&IniFile::from_str("[Basic]\n")).skip_score,
            None
        );
    }

    #[test]
    fn parse_special_flags_bridge_override() {
        let ini = IniFile::from_str(
            "[SpecialFlags]\nMCVDeploy=yes\nInitialVeteran=yes\nTiberiumGrows=yes\nTiberiumSpreads=no\nDestroyableBridges=no\nInert=yes\n",
        );
        let flags = parse_special_flags_section(&ini);
        assert_eq!(flags.mcv_deploy, Some(true));
        assert_eq!(flags.initial_veteran, Some(true));
        assert_eq!(flags.tiberium_grows, Some(true));
        assert_eq!(flags.tiberium_spreads, Some(false));
        assert_eq!(flags.destroyable_bridges, Some(false));
        assert_eq!(flags.inert, Some(true));
    }

    #[test]
    fn parse_special_flags_harvester_immune_key_and_campaign_default() {
        let ini = IniFile::from_str("[SpecialFlags]\nHarvesterImmune=yes\n");
        assert_eq!(
            parse_special_flags_section(&ini).harvester_immune,
            Some(true)
        );

        let ini = IniFile::from_str("[SpecialFlags]\nTiberiumGrows=yes\n");
        let mut flags = parse_special_flags_section(&ini);
        assert_eq!(flags.harvester_immune, None);
        flags.resolve_campaign_defaults(Some(&SpecialFlagsSection {
            harvester_immune: Some(true),
            ..SpecialFlagsSection::default()
        }));
        assert_eq!(flags.harvester_immune, Some(true));

        let mut cold = parse_special_flags_section(&ini);
        cold.resolve_campaign_defaults(None);
        assert_eq!(cold.harvester_immune, Some(false));
    }

    #[test]
    fn missing_special_flags_mcvdeploy_defaults_to_none() {
        let ini = IniFile::from_str("[SpecialFlags]\nDestroyableBridges=yes\n");
        let flags = parse_special_flags_section(&ini);
        assert_eq!(flags.mcv_deploy, None);
        assert_eq!(flags.destroyable_bridges, Some(true));

        let ini = IniFile::from_str("[Basic]\nName=No Special Flags\n");
        assert_eq!(parse_special_flags_section(&ini).mcv_deploy, None);
    }

    #[test]
    fn specialflags_destroyablebridges_map_override_campaign_only() {
        let flags = SpecialFlagsSection {
            destroyable_bridges: Some(false),
            ..SpecialFlagsSection::default()
        };

        assert!(!flags.effective_destroyable_bridges(BridgeDestroyabilityMode::CampaignOrEditor));
        assert!(flags.effective_destroyable_bridges(
            BridgeDestroyabilityMode::SkirmishOrMultiplayer {
                bridge_destruction: true,
            }
        ));
    }

    #[test]
    fn skirmish_bridge_destruction_option_controls_active_destroyable_bridges() {
        let flags = SpecialFlagsSection {
            destroyable_bridges: Some(true),
            ..SpecialFlagsSection::default()
        };

        assert!(!flags.effective_destroyable_bridges(
            BridgeDestroyabilityMode::SkirmishOrMultiplayer {
                bridge_destruction: false,
            }
        ));
        assert!(
            SpecialFlagsSection::default().effective_destroyable_bridges(
                BridgeDestroyabilityMode::SkirmishOrMultiplayer {
                    bridge_destruction: true,
                }
            )
        );
    }

    #[test]
    fn a_briefing_past_the_ini_readers_511_bytes_reads_whole_with_each_at_a_new_line() {
        let orders = "-Hold the bridge ".repeat(40);
        let map = format!(
            "[Map]\r\nBriefing=Not this\r\n[Basic]\r\nName=Bridge\r\n\
             Briefing=Welcome  to Bridge@@@ Orders:@{orders}@@Good luck ; aside\r\n"
        );
        assert!(map.lines().any(|line| line.len() > 511));
        assert_eq!(
            briefing_text(map.as_bytes()),
            Some(format!(
                "Welcome to Bridge\n\nOrders:\n{}\n\nGood luck",
                orders.trim_end()
            ))
        );
    }

    #[test]
    fn a_string_table_name_in_place_of_a_briefing_is_no_briefing() {
        assert_eq!(briefing_text(b"[Basic]\nBriefing=Brief:TRN01\n"), None);
        assert_eq!(
            briefing_text(b"[BASIC]\nbriefing=MISSION BRIEFING:@Retake the coast.\n").as_deref(),
            Some("MISSION BRIEFING:\nRetake the coast.")
        );
    }

    #[test]
    fn a_local_briefing_resolves_its_csf_label_and_keeps_paragraphs() {
        let csf = crate::assets::csf_file::test_csf(&[(
            "Brief:Bridge",
            "  Retake  the bridge.\r\n\r\n다리를@지켜라  ",
        )]);
        let map = b"[Basic]\nBriefing=brief:BRIDGE\n";
        assert_eq!(
            briefing_text_with_csf(map, Some(&csf)).as_deref(),
            Some("Retake the bridge.\n\n다리를\n지켜라")
        );
        assert_eq!(briefing_text(map), None);
        assert_eq!(
            briefing_text_with_csf(b"[Basic]\nBriefing=Brief:Unknown\n", Some(&csf)),
            None
        );
    }
}
