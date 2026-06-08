use super::*;

#[test]
fn team_lookup_events_preserve_names_order_and_do_not_allocate() {
    use crate::rules::{ini_parser::IniFile, team_ai_ini::TeamAiIniRegistry};

    let long_name = "N".repeat(48);
    let fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0=MISSING\n1=FIRST\n2=SECOND\n\
         [FIRST]\nName=SECOND\n[SECOND]\nName={long_name}Z\n"
    ));
    let map = crate::map::map_file::MapFile::from_ini(IniFile::from_str(&format!(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [TeamTypes]\n0=CASE_MISSING\n1=case_missing\n\
         [case_missing]\nName=PHANTOM\nTag=BAD\n\
         [Triggers]\nT=Neutral,<none>,lookup,0,1,1,1,0\n\
         [Events]\nT=5,1,1,SECOND,1,1,GHOST,1,1, SECOND,1,1,{long_name},1,1,PHANTOM\n\
         [Actions]\nT=1,7,1,LATE,0,0,0,0,A\n"
    )))
    .unwrap();
    let teams = TeamAiIniRegistry::from_sources(&fixed, &map.ini, RulePolicy::stock_multiplayer());
    let definitions = RuntimeDefinitions::read_map(&map, &teams, None, None, None);

    assert_eq!(
        definitions.team_types,
        ["MISSING", "FIRST", "SECOND", "CASE_MISSING", "LATE"]
    );
    assert_eq!(definitions.team_tags, [None; 5]);
    assert!(
        definitions.tag_types.is_empty(),
        "retained-case body is absent"
    );
    let event_names: Vec<_> = definitions.trigger_types[0]
        .events
        .iter()
        .map(|event| event.condition.team_name.as_deref())
        .collect();
    assert_eq!(
        event_names,
        [None, Some("SECOND"), None, None, Some("FIRST")]
    );
}
use crate::rules::rule_policy::RulePolicy;
use crate::sim::team_script_vm::create_team;
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::trigger_runtime::events::has_occurred;
use crate::sim::trigger_runtime::events::register_live_trigger_event;
use crate::sim::trigger_runtime::lifecycle::construct_trigger_tag;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::trigger_runtime::lifecycle::validate_restored_trigger_runtime;
use crate::sim::world::classify_object;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::house_by_country_index;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::sight_height_grid;
use crate::sim::world::sight_reveal_config;
use crate::sim::world::{DeferredDeleteQueue, DeferredDeleteTicket};
use crate::util::save_codec;
use serde_json::{Value, json};
use std::collections::HashMap;
#[path = "trigger_runtime_native_reveal_tests.rs"]
mod reveal_dispatch;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

#[test]
#[ignore = "slow; CI runs it"]
fn funds_event_sov06_retail_cash_taunt_reaches_named_eva_once() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let raw = assets.get_ref("SOV06LMD.MAP").unwrap();
    assert_eq!(
        crate::util::sha256::sha256_hex(raw),
        "f55b65fd33a53dd03f61b48259d7732d260a4f97170e6dcf0767a61af82403a4"
    );
    let map = crate::map::map_file::MapFile::from_bytes(raw).unwrap();
    let named = assets.resolve_ref("SOV06LMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "SOV06LMD.INI")
            .unwrap()
            .ini
    });
    let mut rules_owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (rules, _, _, _) = rules_owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    let eva = crate::rules::sound_ini::EvaRegistry::from_ini(
        &IniFile::from_bytes(assets.get_ref("EVAMD.INI").unwrap()).unwrap(),
    );
    let cue = eva.index_of("Mis_xs6_YuriCashTaunt").unwrap();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let mut sim = Simulation::with_seed(31);

    crate::sim::scenario_bootstrap::initialize_map_roster_houses(
        &mut sim,
        &roster,
        &rules,
        Some(&map.ini),
    );
    let owner = sim.interner.get("Russians").unwrap();
    assert_eq!(
        crate::sim::credit_income::available_money(&sim.houses, owner),
        70000
    );
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &Default::default(),
        Some(&eva),
        None,
        None,
    );
    let typ = sim
        .trigger_runtime
        .definitions
        .tag_type("0D6BF7EC")
        .unwrap();
    let tag = shared_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        typ,
    );
    let live = sim.trigger_runtime.tag(tag).unwrap().triggers[0];
    let definition = &sim.trigger_runtime.definitions.trigger_types
        [sim.trigger_runtime.trigger(live).unwrap().type_index];
    assert_eq!(definition.id, "0D6BF95C");
    assert_eq!(
        (
            definition.events[0].condition.kind,
            definition.events[0].condition.value
        ),
        (52, 10000)
    );
    for (spend, expected_cues) in [(59999, 0), (1, 1), (0, 1)] {
        crate::sim::credit_income::spend_money(&mut sim.houses, owner, spend);
        sim.dispatch_live_tag_event(
            tag,
            TagEventInput {
                kind: EVENT_ANY,
                ..Default::default()
            },
            &mut Vec::new(),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(
            sim.sound_events
                .iter()
                .filter(
                    |event| matches!(event, SimSoundEvent::TriggerEva { index } if *index == cue)
                )
                .count(),
            expected_cues
        );
    }
    assert_eq!(sim.trigger_runtime.action_trace, [(21, cue)]);
}

#[test]
#[ignore = "slow; CI runs it"]
fn building_loss_event_retail_all04_sets_the_rescue_route_local() {
    use crate::rules::{process_owner::NativeScenarioRulesPrefix, ruleset::CountryIdx};
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let raw = assets.get_ref("ALL04DMD.MAP").unwrap();
    assert_eq!(
        crate::util::sha256::sha256_hex(raw),
        "f1621a21e7221c1e475a52dccd4a04bb3125f8a095377c917e2122019f2157b2"
    );
    let map = crate::map::map_file::MapFile::from_bytes(raw).unwrap();
    let named = assets.resolve_ref("ALL04DMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "ALL04DMD.INI")
            .unwrap()
            .ini
    });
    let mut rules_owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (rules, _, _, _) = rules_owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let mut sim = Simulation::with_seed(31);
    crate::sim::scenario_bootstrap::initialize_map_roster_houses(
        &mut sim,
        &roster,
        &rules,
        Some(&map.ini),
    );
    let owner = house_by_country_index(&sim.interner, &sim.houses, CountryIdx(9), &rules).unwrap();
    assert_eq!(sim.interner.resolve(owner), "YuriCountry");
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &Default::default(),
        None,
        None,
        None,
    );
    let typ = sim
        .trigger_runtime
        .definitions
        .tag_type("07C973FC")
        .unwrap();
    let tag = shared_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        typ,
    );
    let live = sim.trigger_runtime.tag(tag).unwrap().triggers[0];
    let definition = &sim.trigger_runtime.definitions.trigger_types
        [sim.trigger_runtime.trigger(live).unwrap().type_index];
    assert_eq!(definition.id, "07C9797C");
    assert_eq!(
        (
            definition.events[0].condition.kind,
            definition.events[0].condition.value
        ),
        (10, 9)
    );
    assert!(!sim.trigger_runtime.locals_set.contains(&10));

    for (buildings, expected) in [(1, false), (0, true), (1, true)] {
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .tracking_mut_for_test()
            .set_buildings_for_test(buildings);
        sim.dispatch_live_tag_event(
            tag,
            TagEventInput {
                kind: EVENT_ANY,
                ..Default::default()
            },
            &mut Vec::new(),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(sim.trigger_runtime.locals_set.contains(&10), expected);
    }
    assert_eq!(sim.trigger_runtime.action_trace, [(56, 10)]);

    let rescue = sim
        .trigger_runtime
        .definitions
        .trigger_types
        .iter()
        .find(|typ| typ.id == "07BC56CC")
        .unwrap();
    assert!(
        rescue
            .events
            .iter()
            .any(|event| event.condition.kind == 36 && event.condition.value == 10)
    );
}

fn native_rng_hash(hex: &str) -> String {
    let bytes: Vec<_> = hex
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    crate::util::sha256::sha256_hex(&bytes)
}

struct All01ChargeInputs {
    rules: crate::rules::ruleset::RuleSet,
    map: crate::map::map_file::MapFile,
    assets: crate::assets::asset_manager::AssetManager,
    fixed_art: crate::rules::ini_parser::IniFile,
}

fn all01_charge_inputs(corpus: &Value) -> Option<All01ChargeInputs> {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let raw_map = assets.get_ref("ALL01UMD.MAP").expect("retail ALL01");
    let map = crate::map::map_file::MapFile::from_bytes(raw_map).unwrap();
    assert_eq!(
        crate::util::sha256::sha256_hex(raw_map),
        corpus["retail_inputs"]["map_sha256"]
    );
    for (name, record) in [("RULESMD.INI", "rulesmd"), ("ARTMD.INI", "artmd")] {
        assert_eq!(
            crate::util::sha256::sha256_hex(assets.get_ref(name).unwrap()),
            corpus["retail_inputs"][record]["sha256"],
            "{name} byte identity"
        );
    }
    let language = corpus["retail_inputs"]["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["file"] == "LANGRULE.INI")
        .unwrap();
    let language_bytes = assets.get_ref("LANGRULE.INI");
    assert_eq!(
        language_bytes.is_none(),
        language["absent"].as_bool().unwrap_or(false)
    );
    if let Some(bytes) = language_bytes {
        assert_eq!(crate::util::sha256::sha256_hex(bytes), language["sha256"]);
    }

    let named = assets.resolve_ref("ALL01UMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "ALL01UMD.INI")
            .expect("present campaign INI parses")
            .ini
    });
    assert_eq!(
        json!(named.is_some()),
        corpus["retail_inputs"]["scenario_ini"]["selected_input_present"],
        "campaign INI selection matches the native input boundary"
    );
    let mut rules_owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (rules, _, fixed_art, _) = rules_owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    Some(All01ChargeInputs {
        rules,
        map,
        assets,
        fixed_art,
    })
}

fn stock_state(sim: &Simulation, draws: usize) -> Value {
    let runtime = &sim.trigger_runtime;
    let tag_name = |id: usize| {
        runtime.definitions.tag_types[runtime.tag(id).unwrap().type_index]
            .id
            .clone()
    };
    let live_tags: Vec<_> = runtime
        .tag_order
        .iter()
        .map(|&id| {
            let tag = runtime.tag(id).unwrap();
            let triggers: Vec<_> = tag
                .triggers
                .iter()
                .map(|&id| {
                    let live = runtime.trigger(id).unwrap();
                    json!({ "type": runtime.definitions.trigger_types[live.type_index].id,
                "enabled": i32::from(live.enabled), "pending": i32::from(live.pending),
                "start": live.timer.start_frame(), "duration": live.timer.duration(),
                "completed": live.completed })
                })
                .collect();
            json!({ "type": tag_name(id), "refs": tag.refs, "pending": i32::from(tag.pending),
            "guard": i32::from(tag.dispatch_guard), "triggers": triggers })
        })
        .collect();
    let houses: serde_json::Map<_, _> = sim
        .houses
        .order()
        .iter()
        .map(|house| {
            let tags: Vec<_> = runtime
                .house_tags
                .get(house)
                .into_iter()
                .flatten()
                .map(|&tag| tag_name(tag))
                .collect();
            (sim.interner.resolve(*house).to_string(), json!(tags))
        })
        .collect();
    json!({ "frame": sim.session.binary_frame(), "live_tags": live_tags,
        "logic_tags": runtime.logic_tags.iter().map(|&tag| tag_name(tag)).collect::<Vec<_>>(),
        "map_tags": runtime.map_tags.iter().map(|&tag| tag_name(tag)).collect::<Vec<_>>(),
        "house_tags": houses, "rng_draws": draws, "logic_cursor": runtime.logic_cursor,
        "dispatches": runtime.dispatch_trace.iter().map(|&(tag, kind)| (tag_name(tag), kind)).collect::<Vec<_>>() })
}

fn compare_stock_state(sim: &Simulation, draws: usize, expected: &Value) {
    let actual = stock_state(sim, draws);
    for (key, value) in actual.as_object().unwrap() {
        assert_eq!(value, &expected[key], "{}: {key}", expected["phase"]);
    }
}

fn supplied_definitions(input: &Value) -> RuntimeDefinitions {
    let default = json!([{ "events": [[47,0]], "actions": [[28,7]] }]);
    let triggers = input
        .get("triggers")
        .unwrap_or(&default)
        .as_array()
        .unwrap();
    let mut definitions = RuntimeDefinitions::default();
    for (index, trigger) in triggers.iter().enumerate() {
        let flags = trigger.get("flags").cloned().unwrap_or(json!([1, 1, 1, 1]));
        let events = trigger["events"]
            .as_array()
            .map_or_else(Vec::new, |events| {
                events
                    .iter()
                    .map(|event| EventCondition {
                        kind: integer(&event[0]),
                        value: integer(&event[1]),
                        ..EventCondition::default()
                    })
                    .collect()
            });
        let actions = trigger["actions"]
            .as_array()
            .map_or_else(Vec::new, |actions| {
                actions
                    .iter()
                    .map(|action| RuntimeAction {
                        entry: ActionEntry {
                            kind: integer(&action[0]),
                            params: Vec::new(),
                            waypoint_index: Some(0),
                        },
                        value: Some(integer(&action[1])),
                        reference: action
                            .get(2)
                            .map(|target| DefinitionReference::Trigger(integer(target) as usize)),
                        sound: None,
                    })
                    .collect()
            });
        definitions.trigger_types.push(TriggerType {
            id: format!("TRIGGER{index}"),
            owner: Some("Americans".into()),
            linked: (index + 1 < triggers.len()).then_some(index + 1),
            enabled: integer(&flags[3]) != 0,
            difficulty: [
                integer(&flags[0]) != 0,
                integer(&flags[1]) != 0,
                integer(&flags[2]) != 0,
            ],
            events: events.into_iter().map(RuntimeEvent::from).collect(),
            transfer_on_capture: flags.get(4).is_some_and(|value| integer(value) != 0),
            actions,
        });
    }
    for index in 0..8 {
        definitions.tag_types.push(TagType {
            id: format!("TAG{index}"),
            name: format!("TAG{index}"),
            repeat: input.get("repeat").map_or(2, integer),
            trigger: (!triggers.is_empty()).then_some(0),
        });
    }
    definitions
}

fn supplied_house(sim: &mut Simulation, input: &Value) -> crate::sim::intern::InternedId {
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, Some(owner), false, 0, 10);
    if input["active_cleanup"].as_bool().unwrap_or(false) {
        house.supply_allow_win_tag_state(
            input.get("allow_win_count").map_or(3, integer),
            CdTimer::from_raw(-1, 99),
        );
    }
    sim.houses.register(house);
    owner
}

fn supplied_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[Countries]\n0=Americans\n[Americans]\nName=United States\n",
    ))
    .unwrap()
}

fn history_state(
    sim: &Simulation,
    input: &Value,
    identities: &[usize],
    objects: &[u64],
    returned: Option<i32>,
    draws: usize,
    house: crate::sim::intern::InternedId,
) -> Value {
    let runtime = &sim.trigger_runtime;
    let mixed = input["mixed_deferred_queue"].as_bool().unwrap_or(false);
    let ticket_value = |ticket: DeferredDeleteTicket| match ticket {
        DeferredDeleteTicket::Object(id) => json!([
            "object",
            objects.iter().position(|&object| object == id).unwrap()
        ]),
        DeferredDeleteTicket::Tag(id) => {
            json!(["tag", identities.iter().position(|&tag| tag == id).unwrap()])
        }
        DeferredDeleteTicket::Trigger(id) => json!(["trigger", id]),
        DeferredDeleteTicket::Overlay(_) | DeferredDeleteTicket::DiskLaser(_) => {
            panic!("mixed Object/Tag/Trigger controls contain no Overlay/DiskLaser")
        }
    };
    let destructs: Vec<_> = sim
        .lifecycle_test_events_for_test()
        .iter()
        .filter_map(|event| match event {
            crate::sim::world::LifecycleTestEvent::DeferredDeleteSelected { ticket } => {
                Some(*ticket)
            }
            _ => None,
        })
        .collect();
    let tags: Vec<_> = identities
        .iter()
        .map(|&index| {
            let Some(tag) = runtime.tag(index) else {
                return Value::Null;
            };
            let triggers: Vec<_> = tag
                .triggers
                .iter()
                .map(|&index| {
                    let trigger = runtime.trigger(index).unwrap();
                    json!({ "type": trigger.type_index, "enabled": i32::from(trigger.enabled),
                "pending": i32::from(trigger.pending), "start": trigger.timer.start_frame(),
                "duration": trigger.timer.duration(), "completed": trigger.completed })
                })
                .collect();
            json!({ "refs": tag.refs, "pending": i32::from(tag.pending), "triggers": triggers })
        })
        .collect();
    let pending_tags: Vec<_> = sim
        .substrate
        .pending_delete
        .retained_tickets()
        .filter_map(|pending| match pending {
            DeferredDeleteTicket::Tag(index) => {
                Some(identities.iter().position(|id| *id == index).unwrap())
            }
            _ => None,
        })
        .collect();
    let mut state = json!({ "returned": returned, "tags": tags, "actions": runtime.action_trace,
        "rng_draws": draws, "pending_count": sim.substrate.pending_delete.len(), "pending_tags": pending_tags,
        "globals": runtime.globals_set, "locals": runtime.locals_set, "changed": i32::from(runtime.dirty[0]) });
    if input["scenario_timer"].as_bool().unwrap_or(false) {
        let timer = sim.session.scenario_timer_view();
        state["scenario_timer"] = json!({
            "running": timer.is_some(),
            "remaining": timer.map_or(0, |(remaining, _)| remaining),
        });
    }
    if input["lifecycle"].as_bool().unwrap_or(false) {
        let tags = runtime.tag_order.len();
        let triggers = runtime.trigger_order.len();
        state["frees"] = if input["operations"].as_array().is_some_and(|operations| {
            operations
                .iter()
                .any(|operation| operation[0] == "dispose_object")
        }) {

            assert!(runtime.freed_trace.is_empty());
            json!(
                sim.lifecycle_test_events_for_test()
                    .iter()
                    .filter_map(|event| match event {
                        crate::sim::world::LifecycleTestEvent::FinalizedCommon { stable_id }
                            if objects.contains(stable_id) =>
                            Some("object"),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            )
        } else if mixed {
            json!(
                destructs
                    .iter()
                    .map(|ticket| match ticket {
                        DeferredDeleteTicket::Object(_) => "object",
                        DeferredDeleteTicket::Tag(_) => "tag",
                        DeferredDeleteTicket::Trigger(_) => "trigger",
                        DeferredDeleteTicket::Overlay(_) | DeferredDeleteTicket::DiskLaser(_) =>
                            unreachable!(),
                    })
                    .collect::<Vec<_>>()
            )
        } else {
            json!(runtime.freed_trace)
        };

        let retained_objects = if mixed {
            objects
                .iter()
                .filter(|&&id| {
                    classify_object(
                        &sim.substrate.logic,
                        &sim.substrate.entities,
                        &sim.substrate.anims,
                        &sim.substrate.voxel_anims,
                        &sim.substrate.spotlights,
                        &sim.substrate.particle_systems,
                        &sim.terrain_objects,
                        &sim.projectiles,
                        &sim.waves,
                        sim.smudge_grid.as_ref(),
                        id,
                    )
                    .is_some()
                })
                .count()
        } else {
            objects.len()
        };
        state["registry_counts"] = json!({ "abstract": tags + triggers + retained_objects,
            "tag_trigger_base": tags + triggers, "tag": tags, "trigger": triggers,
            "pending": sim.substrate.pending_delete.len(), "cell_tags": runtime.cell_tags.len(),
            "logic_tags": runtime.logic_tags.len(), "map_tags": runtime.map_tags.len(),
            "object": retained_objects, "object_base": retained_objects, "object_base_b": retained_objects });
        state["object_tags"] = json!(
            objects
                .iter()
                .map(|id| runtime
                    .attachments
                    .get(&TagAttachment::Object(*id))
                    .map(|tag| identities
                        .iter()
                        .position(|identity| identity == tag)
                        .unwrap()))
                .collect::<Vec<_>>()
        );
    }
    if mixed {
        state["pending_tickets"] = json!(
            sim.substrate
                .pending_delete
                .retained_tickets()
                .map(ticket_value)
                .collect::<Vec<_>>()
        );
        state["destruct_order"] =
            json!(destructs.into_iter().map(ticket_value).collect::<Vec<_>>());
        state["object_alive"] = json!(
            objects
                .iter()
                .map(|&id| sim
                    .substrate
                    .entities
                    .get(id)
                    .map(|entity| i32::from(entity.lifecycle.object_alive())))
                .collect::<Vec<_>>()
        );
    }
    if input["polling"].as_bool().unwrap_or(false) {
        state["dispatches"] = json!(
            runtime
                .dispatch_trace
                .iter()
                .map(|(tag, kind)| (
                    identities
                        .iter()
                        .position(|identity| identity == tag)
                        .unwrap(),
                    *kind
                ))
                .collect::<Vec<_>>()
        );
        state["logic_tags"] = json!(
            runtime
                .logic_tags
                .iter()
                .map(|tag| identities
                    .iter()
                    .position(|identity| identity == tag)
                    .unwrap())
                .collect::<Vec<_>>()
        );
        state["scenario_flags"] = json!(runtime.dirty.map(i32::from));
    }
    if input["active_cleanup"].as_bool().unwrap_or(false) {
        let (count, timer) = sim.houses[&house].allow_win_tag_state();
        state["logic_cursor"] = json!(runtime.logic_cursor);
        state["map_cursor"] = json!(runtime.map_cursor);
        state["allow_win_count"] = json!(count);
        state["allow_win_timer"] = json!([timer.start_frame(), timer.duration()]);
    }
    state
}
