#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::rules::color_scheme::ColorSchemeEntry;
use crate::rules::house_colors::{DEFAULT_SCHEME_ENTRY, HouseColorIndex};
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::{crt_atoi, strtok};
use crate::rules::ruleset::RuleSet;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScenarioBasePlanNode {
    pub type_or_control: i32,
    pub packed_cell: u32,
    pub filled: bool,
    pub retry_count: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScenarioBasePlanDefinition {
    pub percent_built: i32,
    pub nodes: Vec<ScenarioBasePlanNode>,
}

const fn pack_scenario_base_plan_cell(x: i32, y: i32) -> u32 {
    (x as i16 as u16 as u32) | ((y as i16 as u16 as u32) << 16)
}

pub type HouseColorMap = HashMap<String, HouseColorIndex>;

pub type HouseAllianceMap = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseDefinition {
    pub name: String,

    pub color: HouseColorIndex,

    pub country: Option<String>,

    pub side: Option<String>,

    pub player_control: Option<bool>,

    pub iq: i32,

    #[serde(default)]
    pub ui_name: Option<String>,

    pub allies: u32,

    pub base_plan: ScenarioBasePlanDefinition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScenarioHouseParameters {
    pub tech_level: i32,
    pub credits: i32,
    pub edge: i32,
    pub ratio_team_aircraft: i32,
    pub ratio_team_infantry: i32,
    pub ratio_team_units: i32,
}

impl HouseDefinition {
    pub(crate) fn read_scenario_parameters(
        &self,
        ini: &IniFile,
        mission_counter: i32,
    ) -> ScenarioHouseParameters {
        let section = ini.section(&self.name).unwrap_or(IniSection::empty());
        ScenarioHouseParameters {
            tech_level: section.read_int("TechLevel", mission_counter),
            credits: section.read_int("Credits", 0),
            edge: section.read_edge("Edge", -1),
            ratio_team_aircraft: section.read_int("RatioTeamAircraft", 75),
            ratio_team_infantry: section.read_int("RatioTeamInfantry", 75),
            ratio_team_units: section.read_int("RatioTeamUnits", 75),
        }
    }

    pub const fn scenario_current_iq(&self, max_iq_levels: i32) -> i32 {
        if self.iq > max_iq_levels { 1 } else { self.iq }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseRoster {
    pub houses: Vec<HouseDefinition>,
}

pub(crate) fn find_house_index<'a>(
    names: impl IntoIterator<Item = &'a str>,
    requested: &str,
) -> Option<usize> {
    names.into_iter().position(|name| name == requested)
}

impl HouseRoster {
    pub fn color_map(&self) -> HouseColorMap {
        self.houses
            .iter()
            .map(|house| (house.name.clone(), house.color))
            .collect()
    }

    pub fn alliance_map(&self) -> HouseAllianceMap {
        let mut map: HouseAllianceMap = BTreeMap::new();
        for house in &self.houses {
            map.entry(normalize_house_name(&house.name)).or_default();
        }
        for (source_index, house) in self.houses.iter().enumerate() {
            let source = normalize_house_name(&house.name);
            for (target_index, ally) in self.houses.iter().enumerate() {
                if source_index == target_index
                    || house.allies & 1u32.wrapping_shl(target_index as u32) == 0
                {
                    continue;
                }
                let target = normalize_house_name(&ally.name);
                map.entry(source.clone()).or_default().insert(target);
            }
        }
        map
    }
}

pub fn is_allied_with(alliances: &HouseAllianceMap, asker: &str, other: &str) -> bool {
    ally_test(alliances, asker)(other)
}

pub fn ally_test<'a>(
    alliances: &'a HouseAllianceMap,
    asker: &'a str,
) -> impl Fn(&str) -> bool + 'a {
    let allies = with_house_key(asker, |asker| alliances.get(asker));
    move |other| {
        asker.eq_ignore_ascii_case(other)
            || allies.is_some_and(|set| with_house_key(other, |other| set.contains(other)))
    }
}

pub fn are_houses_mutually_allied(alliances: &HouseAllianceMap, a: &str, b: &str) -> bool {
    is_allied_with(alliances, a, b) && is_allied_with(alliances, b, a)
}

pub(crate) fn normalize_house_name(name: &str) -> String {
    name.trim().to_ascii_uppercase()
}

pub(crate) fn with_house_key<R>(name: &str, f: impl FnOnce(&str) -> R) -> R {
    crate::util::native_string::with_ascii_uppercase(name.trim(), f)
}

pub fn parse_house_roster(
    ini: &IniFile,
    schemes: &[ColorSchemeEntry],
    rules: Option<&RuleSet>,
) -> HouseRoster {
    let houses_section = match ini.section("Houses") {
        Some(s) => s,
        None => {
            log::info!("No [Houses] section in map â€” all entities use default Gold color");
            return HouseRoster::default();
        }
    };

    let mut houses = Vec::with_capacity(houses_section.entry_count());

    for key in houses_section.keys() {
        let Some(house_name) = houses_section.read_name(key, 0x14) else {
            continue;
        };

        if houses
            .iter()
            .any(|house: &HouseDefinition| house.name.eq_ignore_ascii_case(house_name))
        {
            log::warn!("[Houses] {key}={house_name} repeats an earlier House; skipped");
            continue;
        }
        let house_name = house_name.to_string();

        let section = ini.section(&house_name);
        let fields = section.unwrap_or(IniSection::empty());
        let country = fields.read_name("Country", 0x80).map(str::to_string);
        let current_color = rules.map_or((DEFAULT_SCHEME_ENTRY * 2 + 1) as i32, |rules| {
            rules
                .scenario_country_name(country.as_deref())
                .map_or(0, |name| rules.country_color_scheme(name))
        });
        let native_color = fields.read_color_scheme(
            "Color",
            current_color,
            schemes.iter().map(|scheme| scheme.name.as_str()),
        );

        let color = usize::try_from(native_color)
            .ok()
            .map(|index| index / 2)
            .filter(|&entry| entry < schemes.len())
            .map_or(HouseColorIndex(DEFAULT_SCHEME_ENTRY as u8), |entry| {
                HouseColorIndex(entry as u8)
            });

        let side = fields.read_name("Side", 0x80).map(str::to_string);
        let player_control = fields.read_bool_value("PlayerControl");
        let iq = fields.read_int("IQ", 0);
        let ui_name = fields.read_name("UIName", 0x20).map(str::to_string);
        let base_plan = parse_scenario_base_plan(section, rules);

        houses.push(HouseDefinition {
            name: house_name,
            color,
            country,
            side,
            player_control,
            iq,
            ui_name,
            allies: 0,
            base_plan,
        });
    }

    let mut roster = HouseRoster { houses };

    for index in 0..roster.houses.len() {
        let allies = ini
            .section_or_empty(&roster.houses[index].name)
            .read_houses_list("Allies", 0, |name| {
                find_house_index(roster.houses.iter().map(|house| house.name.as_str()), name)
            });
        roster.houses[index].allies = allies;
    }
    log::info!(
        "HouseRoster: {} entries parsed from map",
        roster.houses.len()
    );
    roster
}

fn scenario_base_node_key(index: i32) -> ([u8; 4], usize) {
    let index = u32::try_from(index).unwrap_or(0);
    let mut bytes = [b'0'; 4];
    if index < 1000 {
        bytes[0] = b'0' + (index / 100) as u8;
        bytes[1] = b'0' + ((index / 10) % 10) as u8;
        bytes[2] = b'0' + (index % 10) as u8;
        (bytes, 3)
    } else {
        bytes[0] = b'0' + ((index / 1000) % 10) as u8;
        bytes[1] = b'0' + ((index / 100) % 10) as u8;
        bytes[2] = b'0' + ((index / 10) % 10) as u8;
        bytes[3] = b'0' + (index % 10) as u8;
        (bytes, 4)
    }
}

fn parse_scenario_base_plan(
    section: Option<&IniSection>,
    rules: Option<&RuleSet>,
) -> ScenarioBasePlanDefinition {
    let Some(section) = section else {
        return ScenarioBasePlanDefinition::default();
    };
    let percent_built = section.read_int("PercentBuilt", 0);

    const MAX_NODES: i32 = 1024;
    let node_count = section.read_int("NodeCount", 0);
    if node_count > MAX_NODES {
        log::warn!(
            "[{}] NodeCount={node_count} asks for more base nodes than the {MAX_NODES} read",
            section.name
        );
    }
    let node_limit = node_count.clamp(0, MAX_NODES);
    let mut nodes = Vec::with_capacity(usize::try_from(node_limit).unwrap_or(0));
    for index in 0..node_limit {
        let (key_bytes, key_len) = scenario_base_node_key(index);
        let key = std::str::from_utf8(&key_bytes[..key_len]).unwrap_or("");
        let value = section.read_name(key, 0x80).unwrap_or("");
        let mut tokens = strtok(value, &[',']);
        let type_token = tokens.next().unwrap_or("");
        let type_or_control = if value.starts_with('-') {
            crt_atoi(type_token)
        } else {
            rules
                .and_then(|rules| rules.building_type_index(type_token))
                .unwrap_or(-1)
        };
        let x = crt_atoi(tokens.next().unwrap_or(""));
        let y = crt_atoi(tokens.next().unwrap_or(""));
        nodes.push(ScenarioBasePlanNode {
            type_or_control,
            packed_cell: pack_scenario_base_plan_cell(x, y),

            filled: false,
            retry_count: 0,
        });
    }
    ScenarioBasePlanDefinition {
        percent_built,
        nodes,
    }
}

#[cfg(all(test, tests_map))]
mod tests {

    #[test]
    fn a_base_plan_reads_at_most_the_node_cap() {
        let ini = IniFile::from_str(
            "[Americans]\nNodeCount=2000000000\n000=GAPOWR,10,12\n001=GAREFN,14,12\n",
        );
        let plan = parse_scenario_base_plan(ini.section("Americans"), None);
        assert_eq!(plan.nodes.len(), 1024);
        assert_eq!(
            plan.nodes[0].packed_cell,
            pack_scenario_base_plan_cell(10, 12)
        );
    }

    use super::*;

    fn base_plan_rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n1=GACNST\n\
             [GAPOWR]\nStrength=750\n\
             [GACNST]\nStrength=1000\n",
        ))
        .expect("base-plan rules")
    }

    fn test_schemes() -> Vec<ColorSchemeEntry> {
        let raw: &[(&str, [u8; 3])] = &[
            ("LightGold", [25, 255, 255]),
            ("Gold", [43, 239, 255]),
            ("LightGrey", [0, 0, 240]),
            ("Grey", [0, 0, 131]),
            ("Red", [20, 255, 184]),
            ("DarkRed", [0, 230, 255]),
            ("Orange", [25, 230, 255]),
            ("Magenta", [221, 102, 255]),
            ("Purple", [201, 201, 189]),
            ("LightBlue", [119, 143, 255]),
            ("DarkBlue", [153, 214, 212]),
            ("NeonBlue", [185, 156, 238]),
            ("DarkSky", [131, 200, 230]),
            ("Green", [104, 241, 195]),
            ("DarkGreen", [81, 200, 210]),
        ];
        raw.iter()
            .map(|(name, hsv)| ColorSchemeEntry {
                name: name.to_string(),
                hsv: *hsv,
            })
            .collect()
    }

    #[test]
    fn repeated_house_name_keeps_first_entry_and_its_index() {
        let ini: IniFile = IniFile::from_str(
            "[Houses]\n0=GDI\n1=gdi\n2=Nod\n\
             [GDI]\nCountry=America\n\
             [Nod]\nCountry=Russia\nAllies=GDI\n",
        );
        let roster = parse_house_roster(&ini, &test_schemes(), None);
        let names: Vec<_> = roster.houses.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["GDI", "Nod"]);

        assert_eq!(roster.houses[1].allies, 1);
    }

    #[test]
    fn test_parse_standard_houses() {
        let ini: IniFile = IniFile::from_str(
            "[Houses]\n0=Americans\n1=Russians\n\
             [Americans]\nColor=DarkBlue\nSide=Allies\nCountry=America\nPlayerControl=yes\n\
             [Russians]\nColor=DarkRed\nSide=Soviet\nCountry=Russia\nAllies=Confederation,YuriCountry\n",
        );
        let roster = parse_house_roster(&ini, &test_schemes(), None);
        let map = roster.color_map();
        assert_eq!(map.len(), 2);

        assert_eq!(map["Americans"], HouseColorIndex(10));
        assert_eq!(map["Russians"], HouseColorIndex(5));
        assert_eq!(roster.houses[0].side.as_deref(), Some("Allies"));
        assert_eq!(roster.houses[0].country.as_deref(), Some("America"));
        assert_eq!(roster.houses[0].player_control, Some(true));
        assert_eq!(roster.houses[0].iq, 0);
        assert_eq!(roster.houses[1].allies, 1 << 31);
        let alliances = roster.alliance_map();
        for (a, b) in [
            ("Russians", "Confederation"),
            ("YuriCountry", "Russians"),
            ("Americans", "Russians"),
        ] {
            assert!(
                !is_allied_with(&alliances, a, b) && !is_allied_with(&alliances, b, a),
                "{a} {b}"
            );
        }
    }

    #[test]
    fn test_alliance_direction_is_asymmetric() {
        let roster = parse_house_roster(
            &IniFile::from_str(
                "[Houses]\n0=Americans\n1=Russians\n[Americans]\nAllies=Russians\n[Russians]\n",
            ),
            &[],
            None,
        );
        let mut alliances = roster.alliance_map();

        assert!(is_allied_with(&alliances, "Americans", "Russians"));
        assert!(!is_allied_with(&alliances, "Russians", "Americans"));
        assert!(is_allied_with(&alliances, "Russians", "Russians"));
        assert!(!are_houses_mutually_allied(
            &alliances,
            "Americans",
            "Russians"
        ));

        alliances
            .entry("RUSSIANS".to_string())
            .or_default()
            .insert("AMERICANS".to_string());
        assert!(are_houses_mutually_allied(
            &alliances,
            "Americans",
            "Russians"
        ));
    }

    #[test]
    fn long_house_allies_keep_late_members_only_with_ares() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let names: Vec<_> = (0..19).map(|i| format!("Guard{i:02} House")).collect();
            let mut source = String::from("[Houses]\n");
            for (index, name) in names.iter().enumerate() {
                source.push_str(&format!("{index}={name}\n"));
            }
            let list = names[..18].join(",");
            assert!(list.len() > 127 && list.len() < 511);
            for (index, name) in names.iter().enumerate() {
                source.push_str(&format!("[{name}]\nCountry=Russians\n"));
                if index == 0 {
                    source.push_str(&format!("Allies={list}\n"));
                } else if index == 17 {
                    source.push_str(&format!("Allies={}\n", names[0]));
                }
            }
            let roster = parse_house_roster(&IniFile::from_str(&source), &[], None);
            assert_eq!(roster.houses.len(), 19);
            let alliances = roster.alliance_map();
            assert_eq!(is_allied_with(&alliances, &names[0], &names[17]), ares_way);
            assert!(is_allied_with(&alliances, &names[17], &names[0]));
            assert!(is_allied_with(&alliances, &names[0], &names[1]));
            assert!(!is_allied_with(&alliances, &names[1], &names[0]));
            assert!(!is_allied_with(&alliances, &names[0], &names[18]));
            assert!(!is_allied_with(&alliances, &names[18], &names[0]));
        }
    }

    #[test]
    fn ui_name_reads_at_most_31_bytes_and_empty_is_absent() {
        let long = "K".repeat(40);
        let ini = IniFile::from_str(&format!(
            "[Houses]\n0=A\n1=B\n[A]\nUIName={long}\n[B]\nUIName=\n"
        ));
        let roster = parse_house_roster(&ini, &test_schemes(), None);
        assert_eq!(roster.houses[0].ui_name.as_deref(), Some(&long[..31]));
        assert_eq!(roster.houses[1].ui_name, None);
    }

    #[test]
    fn test_missing_color_defaults_to_default_scheme() {
        let ini: IniFile = IniFile::from_str("[Houses]\n0=Neutral\n[Neutral]\nIQ=5\n");
        let roster = parse_house_roster(&ini, &test_schemes(), None);
        let map = roster.color_map();
        assert_eq!(map["Neutral"], HouseColorIndex(DEFAULT_SCHEME_ENTRY as u8));
        assert_eq!(roster.houses[0].iq, 5);
        assert_eq!(roster.houses[0].scenario_current_iq(5), 5);
        assert_eq!(roster.houses[0].scenario_current_iq(4), 1);
    }

    #[test]
    fn gsi_04_05_scenario_nodecount_parses_percent_and_numbered_nodes_in_source_order() {
        let rules = base_plan_rules();
        let ini = IniFile::from_str(
            "[Houses]\n0=AIHouse\n\
             [AIHouse]\nPercentBuilt=-17\nNodeCount=3\n\
             002=GACNST,32768,-32770\n\
             000=GAPOWR,1,2\n\
             001=-5,-32769,65535\n",
        );
        let roster = parse_house_roster(&ini, &test_schemes(), Some(&rules));
        let plan = &roster.houses[0].base_plan;
        assert_eq!(plan.percent_built, -17);
        assert_eq!(
            plan.nodes
                .iter()
                .map(|node| node.type_or_control)
                .collect::<Vec<_>>(),
            [0, -5, 1]
        );
        assert_eq!(plan.nodes[0].packed_cell, 1u32 | (2u32 << 16));
        assert_eq!(plan.nodes[1].packed_cell, 32_767u32 | (65_535u32 << 16));
        assert_eq!(plan.nodes[2].packed_cell, 32_768u32 | (32_766u32 << 16));
        assert!(plan.nodes.iter().all(|node| !node.filled));
        assert!(plan.nodes.iter().all(|node| node.retry_count == 0));
    }

    #[test]
    fn gsi_04_05_scenario_base_plan_coordinates_use_crt_atoi_whitespace() {
        let rules = base_plan_rules();
        let ini = IniFile::from_str(
            "[Houses]\n0=AIHouse\n\
             [AIHouse]\nNodeCount=3\n\
             000=GAPOWR, 10, -11\n\
             001=GACNST,\t+12,\t-13\n\
             002=GAPOWR, 32768, -32770\n",
        );
        let roster = parse_house_roster(&ini, &test_schemes(), Some(&rules));
        let plan = &roster.houses[0].base_plan;

        assert_eq!(plan.nodes[0].packed_cell, 10u32 | (65_525u32 << 16));
        assert_eq!(plan.nodes[1].packed_cell, 12u32 | (65_523u32 << 16));
        assert_eq!(plan.nodes[2].packed_cell, 32_768u32 | (32_766u32 << 16));
        assert_eq!(
            plan.nodes
                .iter()
                .map(|node| node.type_or_control)
                .collect::<Vec<_>>(),
            [0, 1, 0]
        );
    }

    #[test]
    fn gsi_04_05_scenario_base_plan_type_lookup_preserves_native_token_whitespace() {
        let rules = base_plan_rules();
        let ini = IniFile::from_str(
            "[Houses]\n0=AIHouse\n\
             [AIHouse]\nNodeCount=3\n\
             000=GAPOWR,1,2\n\
             001=GAPOWR ,3,4\n\
             002=GACNST\t,5,6\n",
        );
        let roster = parse_house_roster(&ini, &test_schemes(), Some(&rules));
        let plan = &roster.houses[0].base_plan;

        assert_eq!(
            plan.nodes
                .iter()
                .map(|node| node.type_or_control)
                .collect::<Vec<_>>(),
            [0, -1, -1],
            "native passes the comma-delimited type token to FindIndexByName without trimming"
        );
    }

    #[test]
    fn gsi_04_05_scenario_base_plan_row_uses_native_127_byte_prefix() {
        let rules = base_plan_rules();
        let oversized = format!("GAPOWR,{}98,77", " ".repeat(119));
        assert_eq!(oversized.as_bytes()[126], b'9');
        assert_eq!(oversized.as_bytes()[127], b'8');
        let ini = IniFile::from_str(&format!(
            "[Houses]\n0=AIHouse\n\
             [AIHouse]\nNodeCount=3\n\
             000={oversized}\n\
             001=-5, 32768, -32770\n\
             002=GACNST,\t+12,\t-13\n"
        ));
        let roster = parse_house_roster(&ini, &test_schemes(), Some(&rules));
        let plan = &roster.houses[0].base_plan;

        assert_eq!(
            plan.nodes
                .iter()
                .map(|node| node.type_or_control)
                .collect::<Vec<_>>(),
            [0, -5, 1]
        );
        assert_eq!(plan.nodes[0].packed_cell, 9);
        assert_eq!(plan.nodes[1].packed_cell, 32_768u32 | (32_766u32 << 16));
        assert_eq!(plan.nodes[2].packed_cell, 12u32 | (65_523u32 << 16));
    }

    #[test]
    fn house_keys_match_normalized_names() {
        let fits = "a".repeat(64);
        let overflows = "b".repeat(65);
        let padded = format!(" {fits}\t");
        for name in [
            "Americans",
            "  soviet1 \t",
            "Ämericans",
            "",
            fits.as_str(),
            overflows.as_str(),
            padded.as_str(),
        ] {
            assert_eq!(
                with_house_key(name, str::to_owned),
                normalize_house_name(name),
                "{name:?}"
            );
        }
        let mut alliances = HouseAllianceMap::new();
        alliances
            .entry("AMERICANS".into())
            .or_default()
            .insert("BRITISH".into());
        assert!(is_allied_with(&alliances, " americans", "British "));
        assert!(!is_allied_with(&alliances, "British", "Americans"));
    }
}
