#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::{BTreeSet, HashMap};

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::{crt_atoi, strtok, truncate_native_bytes};
use crate::rules::ruleset::RuleSet;

pub use super::waypoints::decode_waypoint_token;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefinitionSelector<'a> {
    Index(i32),
    Name(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionDefinitionReference<'a> {
    Team(DefinitionSelector<'a>),
    Trigger(DefinitionSelector<'a>),
    Tag(DefinitionSelector<'a>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ActionEntry {
    pub kind: i32,
    pub params: Vec<String>,

    pub waypoint_index: Option<u32>,
}

impl ActionEntry {

    pub(crate) fn csf_label(&self) -> &str {
        if self.params.first().map_or(0, |value| crt_atoi(value)) != 4 {
            return "";
        }
        let Some(label) = self.params.get(1) else {
            return "";
        };
        if crt_atoi(label) == -1 {
            return "";
        }
        let label = label.trim_start_matches(|character: char| character <= '\u{20}');
        truncate_native_bytes(label, 31).trim_end_matches(|character: char| character <= '\u{20}')
    }

    pub(crate) fn definition_reference(&self) -> Option<ActionDefinitionReference<'_>> {
        let parameter_type = self.params.first().map_or(0, |value| crt_atoi(value));
        if !matches!(parameter_type, 1 | 2 | 3 | 5) {
            return None;
        }
        let operand = self.params.get(1)?.as_str();
        let index = crt_atoi(operand);
        if index == -1 {
            return None;
        }
        let selector = if operand.len() < 3 {
            DefinitionSelector::Index(index)
        } else {
            DefinitionSelector::Name(operand)
        };
        Some(match parameter_type {
            1 | 5 => ActionDefinitionReference::Team(selector),
            2 => ActionDefinitionReference::Trigger(selector),
            3 => ActionDefinitionReference::Tag(selector),
            _ => unreachable!("definition parameter type was admitted above"),
        })
    }

    pub fn literal_value(&self) -> Option<i32> {
        let number = |index| {
            self.params
                .get(index)
                .map_or(0, |value: &String| crt_atoi(value))
        };
        match number(0) {
            0 | 11 => Some(number(1)),
            5 | 9 => Some(number(6)),
            6..=8 => None,
            _ => Some(0),
        }
    }

    pub(crate) fn auxiliary_value(&self) -> i32 {
        if self.params.first().map_or(0, |value| crt_atoi(value)) != 11 {
            return 0;
        }
        self.params.get(6).map_or(0, |value| crt_atoi(value))
    }

    pub(crate) fn inline_type_name(&self) -> &str {
        if !matches!(
            self.params.first().map_or(0, |value| crt_atoi(value)),
            9 | 10
        ) {
            return "";
        }
        let value = self.params.get(1).map_or("", String::as_str);
        truncate_native_bytes(value.split('\0').next().unwrap_or(""), 24)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapAction {
    id: String,
    fields: Vec<String>,
    entries: Vec<ActionEntry>,
}

impl MapAction {

    pub fn entries(&self) -> &[ActionEntry] {
        &self.entries
    }
}

pub type ActionMap = HashMap<String, MapAction>;

pub fn read_waypoint_token(token: Option<&str>) -> Option<u32> {
    match token {
        None | Some("") => Some(0),
        Some(token) => decode_waypoint_token(token),
    }
}

pub fn parse_actions(ini: &IniFile) -> ActionMap {
    let Some(section) = ini.section("Actions") else {
        return HashMap::new();
    };

    let mut actions: ActionMap = HashMap::with_capacity(section.entry_count());
    for key in section.keys() {
        let Some(value) = section.read_name(key, 0x200) else {
            continue;
        };
        let id = key.to_string();
        let tokens: Vec<&str> = strtok(value, &[',']).collect();
        let entries = parse_action_entries(&tokens);
        actions.insert(
            id.clone(),
            MapAction {
                id,
                fields: tokens.iter().map(|token| token.to_string()).collect(),
                entries,
            },
        );
    }

    if !actions.is_empty() {
        log::info!("Parsed {} actions from [Actions]", actions.len());
    }
    actions
}

fn parse_action_entries(tokens: &[&str]) -> Vec<ActionEntry> {
    let Some((count, payload)) = tokens.split_first() else {
        return Vec::new();
    };
    let count = usize::try_from(crt_atoi(count)).unwrap_or(0);
    payload
        .chunks(8)
        .take(count)
        .map(|chunk| ActionEntry {
            kind: crt_atoi(chunk[0]),
            params: chunk[1..].iter().map(|param| param.to_string()).collect(),
            waypoint_index: materialize_waypoint_index(
                chunk.get(1).copied(),
                chunk.get(7).copied(),
            ),
        })
        .collect()
}

fn materialize_waypoint_index(param_type: Option<&str>, token_8: Option<&str>) -> Option<u32> {
    if matches!(param_type.map(crt_atoi), Some(5 | 9 | 11)) {

        return Some(0);
    }
    read_waypoint_token(token_8)
}

pub fn trigger_anim_class_roots(rules: &RuleSet, actions: &ActionMap) -> Vec<String> {
    actions
        .values()
        .flat_map(|action| &action.entries)
        .flat_map(|action| {
            if action.kind == 41 {
                return [
                    action
                        .literal_value()
                        .and_then(|index| rules.anim_type_runtime_key_by_index(index))
                        .map(std::borrow::Cow::into_owned),
                    None,
                ];
            }
            match action.kind {
                58 => [
                    rules
                        .anim_type_names
                        .contains("METSMALL")
                        .then_some("METSMALL"),
                    rules
                        .anim_type_names
                        .contains("METLARGE")
                        .then_some("METLARGE"),
                ],
                8 => [rules.general.drop_zone_anim.as_deref(), None],
                _ => [None, None],
            }
            .map(|name| name.map(str::to_owned))
        })
        .flatten()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn test_parse_actions() {
        let ini = IniFile::from_str(
            "[Actions]\nAC_A=2,28,7,0,0,0,0,0,0,112,0,0,0,0,0,0,9\nAC_B=11,Americans,5\n",
        );
        let actions = parse_actions(&ini);
        assert_eq!(actions.len(), 2);
        assert_eq!(
            actions.get("AC_A"),
            Some(&MapAction {
                id: "AC_A".to_string(),
                fields: vec![
                    "2".to_string(),
                    "28".to_string(),
                    "7".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "112".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "0".to_string(),
                    "9".to_string(),
                ],
                entries: vec![
                    ActionEntry {
                        kind: 28,
                        params: vec![
                            "7".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                        ],
                        waypoint_index: None,
                    },
                    ActionEntry {
                        kind: 112,
                        params: vec![
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "0".to_string(),
                            "9".to_string(),
                        ],
                        waypoint_index: None,
                    },
                ],
            })
        );
        assert_eq!(
            actions.get("AC_B").map(|action| action.fields.as_slice()),
            Some(&["11".to_string(), "Americans".to_string(), "5".to_string()][..])
        );

        assert_eq!(
            actions.get("AC_B").map(|action| action.entries.as_slice()),
            Some(
                &[ActionEntry {
                    kind: 0,
                    params: vec!["5".to_string()],
                    waypoint_index: Some(0),
                }][..]
            )
        );
    }

    #[test]
    fn waypoint_tokens_preserve_stock_prefixes_and_extend_exact_labels() {
        for (token, expected) in [
            ("A", Some(0)),
            ("Z", Some(25)),
            ("a", Some(0)),
            ("P", Some(15)),
            ("AA", Some(26)),
            ("aa", Some(26)),
            ("NZ", Some(389)),
            ("ZZ", Some(701)),
            ("AAA", Some(702)),
            ("AAB", Some(703)),
            ("ZZZ", Some(18277)),
            ("zzZ", Some(18277)),
            ("AAAA", Some(26)),
            ("", None),
            ("7", None),
            ("   ", None),
            ("A7", Some(0)),
            ("NZignored", Some(389)),
        ] {
            assert_eq!(decode_waypoint_token(token), expected, "token {token:?}");
        }
    }

    #[test]
    fn action_read_preserves_ctor_zero_but_not_present_whitespace() {
        assert_eq!(read_waypoint_token(None), Some(0));
        assert_eq!(read_waypoint_token(Some("")), Some(0));
        assert_eq!(read_waypoint_token(Some("   ")), None);

        let ini = IniFile::from_str(
            "[Actions]\n\
             EMPTY=1,137,0,0,0,0,0,0,\n\
             MISSING=1,112,0,0,0,0,0,0\n\
             ALPHA=2,48,0,0,0,0,0,0,NZ,112,0,0,0,0,0,0,7\n\
             NUMERIC=3,48,5,0,0,0,0,0,P,112,9,0,0,0,0,0,NZ,137,11,0,0,0,0,0,AA\n",
        );
        let actions = parse_actions(&ini);
        assert_eq!(actions["EMPTY"].entries[0].waypoint_index, Some(0));
        assert_eq!(actions["MISSING"].entries[0].kind, 112);
        assert_eq!(actions["MISSING"].entries[0].params.len(), 6);
        assert_eq!(actions["MISSING"].entries[0].waypoint_index, Some(0));
        assert_eq!(actions["ALPHA"].entries[0].waypoint_index, Some(389));
        assert_eq!(actions["ALPHA"].entries[1].waypoint_index, None);
        assert_eq!(
            actions["NUMERIC"]
                .entries
                .iter()
                .map(|entry| (entry.kind, entry.waypoint_index))
                .collect::<Vec<_>>(),
            vec![(48, Some(0)), (112, Some(0)), (137, Some(0))]
        );
    }

    #[test]
    fn action_read_keeps_padded_three_letter_waypoints_in_multi_action_rows() {
        let ini = IniFile::from_str(
            "[Actions]\nCASE=3,140,0,0,0,0,0,0,ZZZ ,140,0,0,0,0,0,0, aAa\t,140,0,0,0,0,0,0, ZZ\n",
        );
        let actions = parse_actions(&ini);
        let waypoints: Vec<_> = actions["CASE"]
            .entries()
            .iter()
            .map(|entry| entry.waypoint_index)
            .collect();
        assert_eq!(waypoints, [Some(18277), Some(702), None]);
    }

    #[test]
    fn waypoint_cue_flare_asset_root_uses_rules_only_when_the_map_authors_action_eight() {
        let flare = parse_actions(&IniFile::from_str("[Actions]\nCUE=1,8,0,99,0,0,0,0,B\n"));
        let sound = parse_actions(&IniFile::from_str(
            "[Actions]\nCUE=1,98,7,Sound,0,0,0,0,B\n",
        ));
        let rules =
            RuleSet::from_ini(&IniFile::from_str("[General]\nDropZoneAnim=FLARE\n")).unwrap();
        assert_eq!(trigger_anim_class_roots(&rules, &flare), ["FLARE"]);
        assert!(trigger_anim_class_roots(&rules, &sound).is_empty());
        let cleared =
            RuleSet::from_ini(&IniFile::from_str("[General]\nDropZoneAnim=none\n")).unwrap();
        assert!(trigger_anim_class_roots(&cleared, &flare).is_empty());
    }
    #[test]
    #[ignore = "slow; CI runs it"]
    fn waypoint_cue_retail_beacon_binds_and_constructs_through_the_shared_asset_root() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut rules = retail.rules;
        let actions = parse_actions(&IniFile::from_str("[Actions]\nCUE=1,8,0,99,0,0,0,0,B\n"));
        let roots = trigger_anim_class_roots(&rules, &actions);
        assert_eq!(roots, ["BEACON"]);

        rules.bind_scheduler_anim_assets(&roots, &assets, "TEM", "TEMPERATE");
        let mut sim = crate::sim::world::Simulation::with_seed(31);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        sim.session
            .install_waypoints(&std::collections::HashMap::from([(
                1,
                crate::map::waypoints::Waypoint {
                    index: 1,
                    rx: 10,
                    ry: 10,
                },
            )]));
        assert!(
            sim.trigger_drop_zone_flare(&rules, 1),
            "the retail asset closure admits the production constructor"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_map_whose_action_41_names_unbindable_art_still_loads() {

        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
        let Some((root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let index = retail
            .rules
            .anim_type_art_read_states()
            .iter()
            .position(|(name, _)| name == "GAWEAP_3")
            .unwrap();
        let stock = assets.resolve_ref("XMP03T4.MAP").unwrap();
        let mut map = std::str::from_utf8(&stock.bytes).unwrap().to_owned();
        for (section, row) in [
            ("[Triggers]", "QA41=<none>,<none>,QA41,0,1,1,1,0".to_owned()),
            ("[Events]", "QA41=1,13,0,0".to_owned()),
            ("[Actions]", format!("QA41=1,41,0,{index},0,0,0,0,A")),
            ("[Tags]", "QA41_TAG=0,QA41,QA41".to_owned()),
        ] {
            map = map.replacen(section, &format!("{section}\n{row}"), 1);
        }
        let directory = crate::map::source::test_support::TestDirectory::new("action41-art");
        directory.write("action41.map", map.as_bytes());
        let path = directory.path().join("action41.map");
        let name = path.to_str().unwrap();
        let launch = crate::headless_scenario::battle_session(
            name,
            &[(LaunchCountry::Russia, AiDifficulty::Easy)],
        );
        crate::headless_scenario::load_session(&root, name, 41, launch).unwrap();
    }
}
