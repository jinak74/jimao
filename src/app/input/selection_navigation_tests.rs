use super::super::{
    SelectionMutation, reconcile_selection_order_for_sim, resolve_selection_mutation,
    selected_stable_ids_in_order,
};
use super::{
    CategoryNavigation, ObjectDirection, category_key, category_selection, combatant_selection,
    entity_navigation_category, navigation_feedback, next_object, selection_navigation_allowed,
};
use crate::app::input::{camera, entity_pick};
use crate::app::types::{CategoryNavigationKind, TypeSelectInputState, TypeSelectOutcome};
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::Health;
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::docking::bunker_link::BunkerLink;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::ground_pose;
use crate::sim::world::{Simulation, display_layers::DisplayLayer};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Deserialize)]
struct Corpus {
    schema: u32,
    search_cases: Vec<SearchCase>,
    command_histories: Vec<CommandHistory>,
    combatant_histories: Vec<CombatantHistory>,
    combatant_cleanup_histories: Vec<CombatantHistory>,
    veterancy_histories: Vec<CombatantHistory>,
    health_navigation_histories: Vec<CombatantHistory>,
    veterancy_cleanup_histories: Vec<CombatantHistory>,
    veterancy_rank_cases: Vec<serde_json::Value>,
    enslaved_voice_histories: Vec<CombatantHistory>,
}

#[derive(Deserialize)]
struct Actor {
    id: u64,
    kind: String,
    health: i32,
    #[serde(default = "fixture_strength_default")]
    strength: i32,
    limbo: bool,
    alive: bool,
    in_playfield: bool,
    discovered: bool,
    selectable: bool,
    #[serde(default)]
    is_selectable_combatant: bool,
    #[serde(default = "positive_primary_default")]
    positive_primary_damage: bool,
    #[serde(default = "single_voice_default")]
    voice_list: Vec<i64>,
    #[serde(default)]
    enslaved_voice_list: Option<Vec<i64>>,
    #[serde(default)]
    veterancy_raw_bits: Option<u32>,
    #[serde(default)]
    cost: i32,
    owner: String,
    slave: bool,
    robot_offline: bool,
    bunker: bool,
    docked: bool,
    cell_building: bool,
    locomotor_swap: bool,
    virtual_1d4: bool,
    mission_only: bool,
    techno_cast: bool,
    coord: [i32; 3],
}

fn positive_primary_default() -> bool {
    true
}

fn fixture_strength_default() -> i32 {

    100
}

fn single_voice_default() -> Vec<i64> {
    vec![101]
}

#[derive(Default, Deserialize)]
struct HouseControls {
    campaign: bool,
    other_human: bool,
    other_control: bool,
    #[serde(default)]
    other_passive: bool,
}

#[derive(Deserialize)]
struct Inputs {
    actors: Vec<Actor>,
    layers: [Vec<Option<u64>>; 5],
    #[serde(default)]
    house: HouseControls,
    #[serde(default = "fixture_seed_default")]
    seed: u64,
    #[serde(default)]
    navigation_trace: bool,
    #[serde(default)]
    enslaved_voice_trace: bool,
}

fn fixture_seed_default() -> u64 {
    1
}

#[derive(Deserialize)]
struct SearchCase {
    id: String,
    #[serde(flatten)]
    inputs: Inputs,
    anchor: Option<u64>,
    direction: String,
    candidate: Option<u64>,
    visits: Vec<Visit>,
    rng_unchanged: bool,
}

#[derive(Deserialize)]
struct Visit {
    id: u64,
    gate: String,
    accepted: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Modes {
    repair: bool,
    sell: bool,
    power: bool,
    planning: bool,
}

#[derive(Deserialize)]
struct CommandHistory {
    id: String,
    #[serde(flatten)]
    inputs: Inputs,
    selected: Vec<u64>,
    directions: Vec<String>,
    follow: Option<u64>,
    #[serde(default)]
    modes: Modes,
    #[serde(default)]
    placement: bool,
    steps: Vec<CommandStep>,
}

#[derive(Deserialize)]
struct CommandStep {
    direction: String,
    selected: Vec<u64>,
    selected_flags: BTreeMap<String, bool>,
    follow: Option<u64>,
    follow_enabled: bool,
    modes: Modes,
    placement: bool,
    selection_mode: u32,
    center_coord: Option<[i32; 3]>,
    redraw: Vec<u32>,
    call_order: Vec<String>,
}

#[derive(Deserialize)]
struct CombatantHistory {
    id: String,
    #[serde(flatten)]
    inputs: Inputs,
    screen_order: Vec<Option<u64>>,
    map_order: Vec<u64>,
    selected: Vec<u64>,
    #[serde(default = "positive_primary_default")]
    voice_enabled: bool,
    #[serde(default)]
    command_guard: u32,
    #[serde(default)]
    csf_sha256: Option<String>,
    steps: Vec<serde_json::Value>,
    rng_before_hex: BTreeMap<String, String>,
    rng_after_hex: BTreeMap<String, String>,
    main_next_four: Vec<u32>,
}

fn boundary_ids(boundary: &serde_json::Value) -> Vec<u64> {
    serde_json::from_value(boundary["selected"].clone()).unwrap()
}

fn boundary_screen_ids(boundary: &serde_json::Value) -> Vec<u64> {

    serde_json::from_value::<Vec<Option<u64>>>(boundary["screen_order"].clone())
        .unwrap()
        .into_iter()
        .flatten()
        .collect()
}

fn boundary_mode(boundary: &serde_json::Value) -> TypeSelectInputState {
    let mut input = TypeSelectInputState::default();
    match boundary["selection_mode"].as_u64().unwrap() {
        0 => {}
        1 => input.finish_combatant_selection(TypeSelectOutcome::Empty, false),
        2 => input.finish_tap(TypeSelectOutcome::Empty, false),
        3 => input.finish_category_navigation(CategoryNavigationKind::Health, true),
        4 => input.finish_category_navigation(CategoryNavigationKind::Veterancy, true),
        mode => panic!("unexpected original selection mode {mode}"),
    }
    input.across_map = boundary["across_map"].as_bool().unwrap();
    input
}

fn native_last_category(value: &serde_json::Value) -> Option<u8> {
    match value.as_i64().unwrap() {
        -1 => None,
        category @ 0..=2 => Some(category as u8),
        other => panic!("unexpected supplied native category {other}"),
    }
}

fn assert_navigation_rng(sim: &Simulation, native: &serde_json::Value, label: &str) {
    for (name, state) in [
        ("main", sim.main_rng().native_state_hex()),
        ("scenario", sim.scenario_rng().native_state_hex()),
        ("mapgen", sim.mapgen_rng().native_state_hex()),
    ] {
        assert_eq!(
            state,
            native[name].as_str().unwrap(),
            "{label}: full {name} cursor/state"
        );
    }
}

fn assert_navigation_boundary(
    input: &crate::app::input::state::MatchInputState,
    sim: &Simulation,
    native: &serde_json::Value,
    label: &str,
) {
    assert_eq!(
        input.selection_order,
        boundary_ids(native),
        "{label}: ledger"
    );
    assert_eq!(
        input.follow_target,
        serde_json::from_value::<Option<u64>>(native["follow"].clone()).unwrap(),
        "{label}: Follow target"
    );
    assert_eq!(
        input.follow_target.is_some(),
        native["follow_enabled"].as_bool().unwrap(),
        "{label}: Follow validity"
    );
    assert_eq!(
        input.type_select.selection_scope_view().0,
        boundary_mode(native).selection_scope_view().0,
        "{label}: shared navigation mode"
    );
    assert_eq!(
        input.type_select.across_map,
        native["across_map"].as_bool().unwrap(),
        "{label}: independent map byte"
    );
    let (candidates, health_category, veterancy_category) =
        input.category_navigation.navigation_view();
    assert_eq!(
        candidates,
        serde_json::from_value::<Vec<u64>>(native["retained_navigation"].clone()).unwrap(),
        "{label}: shared retained snapshot/order"
    );
    assert_eq!(
        health_category,
        native_last_category(&native["health_category"]),
        "{label}: last Health category"
    );
    assert_eq!(
        veterancy_category,
        native_last_category(&native["veterancy_category"]),
        "{label}: last Y category"
    );
    for (id, actor) in native["actor_state"].as_object().unwrap() {
        let id: u64 = id.parse().unwrap();

        let Some(entity) = sim.entities().get(id) else {
            assert!(
                !native["map_order"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|member| member.as_u64() == Some(id)),
                "{label}: unexpected registry loss for{id}"
            );
            continue;
        };
        assert_eq!(
            entity.seldom.selection.is_selected(),
            actor["selected"].as_bool().unwrap(),
            "{label}: committed bit{id}"
        );
        assert_eq!(
            entity.lifecycle.object_alive(),
            actor["alive"].as_bool().unwrap(),
            "{label}: Alive{id}"
        );
        assert_eq!(
            entity.lifecycle.in_limbo(),
            actor["limbo"].as_bool().unwrap(),
            "{label}: Limbo{id}"
        );
        assert_eq!(
            u64::from(entity.veterancy.raw().bits()),
            actor["veterancy_raw_bits"].as_u64().unwrap(),
            "{label}: raw experience{id}"
        );
        if let Some(present) = actor["slave_owner_present"].as_bool() {
            assert_eq!(
                entity.seldom.slave.owner().is_some(),
                present,
                "{label}: existing SlaveOwner{id}"
            );
        }
    }
}

fn navigation_csf(histories: &[CombatantHistory]) -> Option<crate::assets::csf_file::CsfFile> {
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let bytes = assets
        .load_file_from_mix("ra2md.csf")
        .expect("active-retail language table")
        .bytes;
    let sha = crate::util::sha256::sha256_hex(&bytes);
    for history in histories {
        assert_eq!(
            history.csf_sha256.as_deref(),
            Some(sha.as_str()),
            "{}: physical language identity",
            history.id
        );
    }
    Some(crate::assets::csf_file::CsfFile::from_bytes(&bytes).unwrap())
}

fn apply_history_selection(
    sim: &mut Simulation,
    rules: &RuleSet,
    input: &mut crate::app::input::state::MatchInputState,
    mutation: &SelectionMutation,
    voice_enabled: bool,
    step: &serde_json::Value,
    label: &str,
) -> Vec<serde_json::Value> {
    use crate::sim::rng::trace_draws;
    use serde_json::json;

    let before_rng = sim.rng_state();
    let effects = resolve_selection_mutation(
        sim,
        Some(rules),
        std::mem::take(&mut input.selection_order),
        input.follow_target,
        step["before"]["placement"].as_bool().unwrap(),
        false,
        mutation,
    );
    assert_eq!(
        sim.rng_state(),
        before_rng,
        "{label}: selection consumes no RNG"
    );
    let native_adds: Vec<_> = step["selection_calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["name"] == "select" && call["accepted"] == true)
        .map(|call| call["id"].as_u64().unwrap())
        .collect();
    assert_eq!(
        effects.successful_adds, native_adds,
        "{label}: Select admission order"
    );
    if effects.native_selection_mode_reset {
        input.type_select.note_successful_selection_mutation(false);
    }
    input.selection_order = effects.ordered;
    input.follow_target = effects.follow_target;
    let (requests, draws) = trace_draws(|| {
        effects.successful_adds.iter().filter_map(|&id| {
            sim.selection_voice_request(rules, id, voice_enabled).map(|sound| {
                json!({"id": id, "sound_id": sound.strip_prefix("Sound").unwrap().parse::<i64>().unwrap()})
            })
        }).collect::<Vec<_>>()
    });
    assert_eq!(
        requests,
        *step
            .get("accepted_voice_requests")
            .unwrap_or(&step["voice_requests"])
            .as_array()
            .unwrap(),
        "{label}: accepted presentation voices"
    );
    assert_eq!(
        draws
            .iter()
            .map(|draw| draw["value"].clone())
            .collect::<Vec<_>>(),
        *step["main_draws"].as_array().unwrap(),
        "{label}: ordered raw Main voice draws"
    );

    assert!(sim.apply_command(
        "local",
        &Command::Select {
            entity_ids: input.selection_order.clone(),
            additive: !mutation.clear,
        },
        Some(rules),
    ));
    requests
}

fn compare_category_feedback(
    sim: &Simulation,
    rules: &RuleSet,
    input: &crate::app::input::state::MatchInputState,
    kind: CategoryNavigationKind,
    category: u8,
    has_candidates: bool,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    step: &serde_json::Value,
    label: &str,
) {
    let mixed = input.selection_order.iter().any(|&id| {
        entity_navigation_category(sim, rules, id, kind).is_some_and(|value| value != category)
    });
    let mut keys = vec![category_key(kind, category)];
    let displayed_category = if mixed {
        keys.push("MSG:Mixed");
        "MSG:Mixed"
    } else {
        keys[0]
    };
    keys.push(if !has_candidates {
        "MSG:NavEmpty"
    } else if input.selection_order.is_empty() {
        "MSG:NoUnitsSel"
    } else {
        "MSG:UnitsWorth"
    });
    assert_eq!(
        serde_json::json!(keys),
        step["message_keys"],
        "{label}: localized keys"
    );
    let Some(csf) = csf else {

        return;
    };
    let worth = input
        .selection_order
        .iter()
        .filter_map(|&id| sim.entities().get(id))
        .filter_map(|entity| {
            sim.interner()
                .object_type(entity.type_ref(), rules)
                .map(|object| sim.cost_of(entity.owner(), object, rules))
        })
        .fold(0_i32, i32::wrapping_add);
    let text = navigation_feedback(
        has_candidates,
        input.selection_order.len(),
        worth,
        &csf.text(displayed_category),
        &csf.text("MSG:NavEmpty"),
        &csf.text("MSG:NoUnitsSel"),
        &csf.text("MSG:UnitsWorth"),
    );
    let messages = step["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "{label}: one silent navigation message");
    assert_eq!(
        text,
        messages[0]["text"].as_str().unwrap(),
        "{label}: native formatted text"
    );
    assert_eq!(
        messages[0]["silent"], 1,
        "{label}: native message has no sound"
    );
}

fn replay_category_history(
    history: &CombatantHistory,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> usize {
    let (mut sim, rules) = fixture(&history.inputs, &history.selected);
    let before = &history.steps[0]["before"];
    let mut input = crate::app::input::state::MatchInputState::new(Default::default());
    input.type_select = boundary_mode(before);
    input.selection_order = history.selected.clone();
    input.follow_target = serde_json::from_value(before["follow"].clone()).unwrap();

    input.category_navigation = CategoryNavigation {
        candidates: serde_json::from_value(before["retained_navigation"].clone()).unwrap(),
        health_category: native_last_category(&before["health_category"]),
        veterancy_category: native_last_category(&before["veterancy_category"]),
    };
    let current_house = sim.session().current_house().unwrap();
    sim.houses_mut_for_test()
        .get_mut(&current_house)
        .unwrap()
        .set_is_defeated_for_test(history.command_guard != 0);

    sim.session_mut_for_test().set_binary_frame_for_test(1000);
    let rank_cache: BTreeMap<_, _> = sim
        .entities()
        .values()
        .map(|entity| {
            (
                entity.stable_id(),
                (entity.veterancy.rank_cache(), entity.flashing.frames()),
            )
        })
        .collect();
    let mut target_lines = crate::app::presentation::target_lines::TargetLineState::default();
    target_lines.start_timer(before["action_timer"][0].as_u64().unwrap() as u32);
    let timer_before = target_lines.remaining_frames(sim.session().binary_frame());
    let mut category_steps = 0;

    let mut pending_voices: BTreeMap<u64, i64> = if history.inputs.enslaved_voice_trace {
        before["actor_state"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, actor)| (id.parse().unwrap(), actor["queued_voice"].as_i64().unwrap()))
            .collect()
    } else {
        BTreeMap::new()
    };
    for (index, step) in history.steps.iter().enumerate() {
        let label = format!("{} step {index} {}", history.id, step["command"]);
        assert_navigation_boundary(&input, &sim, &step["before"], &label);
        assert_navigation_rng(&sim, &step["rng_before_hex"], &label);
        if history.inputs.enslaved_voice_trace {
            assert!(
                step["accepted_voice_requests"].is_array(),
                "{label}: actual native writes"
            );
            for (&id, &sound) in &pending_voices {
                assert_eq!(
                    sound,
                    step["before"]["actor_state"][id.to_string()]["queued_voice"]
                        .as_i64()
                        .unwrap(),
                    "{label}: prior queued voice{id}"
                );
            }
        }
        let mut accepted_voice_requests = Vec::new();
        match step["command"].as_str().unwrap() {
            "health" | "veterancy" => {
                let kind = if step["command"] == "health" {
                    CategoryNavigationKind::Health
                } else {
                    CategoryNavigationKind::Veterancy
                };
                let screen = boundary_screen_ids(&step["before"]);
                let before_rng = sim.rng_state();
                let result = category_selection(
                    &sim,
                    &rules,
                    &mut input.category_navigation,
                    &input.type_select,
                    kind,
                    &screen,
                    input.selection_order.clone(),
                    step["key_word"].as_u64().unwrap() & 0x100 == 0,
                );
                assert_eq!(
                    sim.rng_state(),
                    before_rng,
                    "{label}: snapshot/rank scan draws no RNG"
                );
                if let Some(result) = result {
                    accepted_voice_requests = apply_history_selection(
                        &mut sim,
                        &rules,
                        &mut input,
                        &result.mutation,
                        history.voice_enabled,
                        step,
                        &label,
                    );
                    compare_category_feedback(
                        &sim,
                        &rules,
                        &input,
                        kind,
                        result.category,
                        result.has_candidates,
                        csf,
                        step,
                        &label,
                    );

                    input
                        .category_navigation
                        .record_category(kind, result.category);
                    input
                        .type_select
                        .finish_category_navigation(kind, result.has_candidates);
                    assert_eq!(
                        input.type_select.selection_scope_view().2,
                        None,
                        "{label}: category feedback supersedes P/T outcome"
                    );
                } else {
                    assert!(
                        sim.houses()[&current_house].is_defeated(),
                        "{label}: authoritative early guard"
                    );
                    for key in [
                        "selection_calls",
                        "voice_requests",
                        "main_draws",
                        "message_keys",
                        "scope_writes",
                        "category_writes",
                    ] {
                        assert!(
                            step[key].as_array().unwrap().is_empty(),
                            "{label}: guarded {key}"
                        );
                    }
                }
                super::super::apply_selection_action_line_policy_at_frame(
                    &mut target_lines,
                    sim.session().binary_frame(),
                    super::super::SelectionActionLinePolicy::Preserve,
                );
                assert_eq!(
                    target_lines.remaining_frames(sim.session().binary_frame()),
                    timer_before,
                    "{label}: actual Preserve timer owner"
                );
                assert_eq!(
                    step["action_timer"], step["before"]["action_timer"],
                    "{label}: original timer bytes retained"
                );
                for key in ["redraw", "cursor_calls", "timer_writes", "detach_calls"] {
                    assert!(
                        step[key].as_array().unwrap().is_empty(),
                        "{label}: no {key}"
                    );
                }
                assert!(step["center_coord"].is_null(), "{label}: no camera request");
                assert_eq!(
                    step["modes"], step["before"]["modes"],
                    "{label}: targeting modes retained"
                );
                assert_eq!(
                    step["placement"], step["before"]["placement"],
                    "{label}: placement retained"
                );
                category_steps += 1;
            }
            "combatant" => {
                input.type_select.prepare_combatant_scope();
                let screen = boundary_screen_ids(&step["before"]);
                let map: Vec<u64> =
                    serde_json::from_value(step["before"]["map_order"].clone()).unwrap();
                let result = combatant_selection(
                    &sim,
                    &rules,
                    &screen,
                    &map,
                    &input.selection_order,
                    step["key_word"].as_u64().unwrap() & 0x100 == 0,
                    input.type_select.across_map,
                );
                accepted_voice_requests = apply_history_selection(
                    &mut sim,
                    &rules,
                    &mut input,
                    &result.mutation,
                    history.voice_enabled,
                    step,
                    &label,
                );
                let outcome = if input.selection_order.is_empty() {
                    TypeSelectOutcome::Empty
                } else if result.across_map {
                    TypeSelectOutcome::Map
                } else {
                    TypeSelectOutcome::Screen
                };
                input
                    .type_select
                    .finish_combatant_selection(outcome, result.across_map);
            }
            "ordinary_select" | "ordinary_deselect" | "unselect_all" => {
                let mut mutation = SelectionMutation::default();
                match step["command"].as_str().unwrap() {
                    "ordinary_select" => mutation.select.push(step["id"].as_u64().unwrap()),
                    "ordinary_deselect" => mutation.deselect.push(step["id"].as_u64().unwrap()),
                    _ => mutation.clear = true,
                }
                accepted_voice_requests = apply_history_selection(
                    &mut sim,
                    &rules,
                    &mut input,
                    &mutation,
                    history.voice_enabled,
                    step,
                    &label,
                );
            }
            "pointer_expiry" => input
                .category_navigation
                .pointer_expired(step["id"].as_u64().unwrap()),
            "supply_veterancy_raw_bits" => {
                sim.entity_mut_for_test(step["id"].as_u64().unwrap())
                    .unwrap()
                    .veterancy
                    .set_raw_for_test(crate::util::native_x87::NativeF32Bits::from_bits(
                        step["bits"].as_u64().unwrap() as u32,
                    ));
            }
            "supply_actor_state" => {
                let entity = sim
                    .entity_mut_for_test(step["id"].as_u64().unwrap())
                    .unwrap();
                for (field, value) in step["fields"].as_object().unwrap() {
                    match field.as_str() {
                        "alive" => entity
                            .lifecycle
                            .set_object_alive_for_test(value.as_bool().unwrap()),
                        "limbo" => entity
                            .lifecycle
                            .set_in_limbo_for_test(value.as_bool().unwrap()),
                        "selected" => entity
                            .seldom
                            .selection
                            .set_selected_for_test(value.as_bool().unwrap()),
                        "health" => entity.health.set_for_test(value.as_i64().unwrap() as i32),
                        other => panic!("unsupported declared actor-state writer {other}"),
                    }
                }
            }
            "supply_command_guard" => {

                sim.houses_mut_for_test()
                    .get_mut(&current_house)
                    .unwrap()
                    .set_is_defeated_for_test(step["value"].as_u64().unwrap() != 0);
            }
            "free_slave_owner_writer" => {

                assert_eq!(step["entry"], "0x6b0b6d", "{label}: original writer");
                assert_eq!(step["stop"], "0x6b0b98", "{label}: writer boundary");
                let entity = sim
                    .entity_mut_for_test(step["id"].as_u64().unwrap())
                    .unwrap();
                *entity.seldom.slave = crate::sim::slave_manager::SlaveLink::for_test(
                    None,
                    entity.seldom.slave.cargo().to_vec(),
                );
            }
            "reset_selection_mode" => input.type_select.note_successful_selection_mutation(false),
            "object_detach_all" | "object_conceal" => {

                let id = step["id"].as_u64().unwrap();
                input.category_navigation.pointer_expired(id);
                accepted_voice_requests = apply_history_selection(
                    &mut sim,
                    &rules,
                    &mut input,
                    &SelectionMutation {
                        deselect: vec![id],
                        ..Default::default()
                    },
                    history.voice_enabled,
                    step,
                    &label,
                );
                let entity = sim.entity_mut_for_test(id).unwrap();
                entity.lifecycle.set_object_alive_for_test(
                    step["actor_state"][id.to_string()]["alive"]
                        .as_bool()
                        .unwrap(),
                );
                entity.lifecycle.set_in_limbo_for_test(
                    step["actor_state"][id.to_string()]["limbo"]
                        .as_bool()
                        .unwrap(),
                );
            }
            "supply_selection_sources" => {
                let map: Vec<u64> = serde_json::from_value(step["map_order"].clone()).unwrap();
                for actor in &history.inputs.actors {
                    if !map.contains(&actor.id) {
                        sim.entities_mut_for_test().remove(actor.id);
                    }
                }
            }
            "type" => {

                input.selection_order = boundary_ids(step);
                input.follow_target = serde_json::from_value(step["follow"].clone()).unwrap();
                input.type_select = boundary_mode(step);
                for actor in &history.inputs.actors {
                    sim.entity_mut_for_test(actor.id)
                        .unwrap()
                        .seldom
                        .selection
                        .set_selected_for_test(
                            step["selected_flags"][actor.id.to_string()]
                                .as_bool()
                                .unwrap(),
                        );
                }
                for draw in step["main_draws"].as_array().unwrap() {
                    assert_eq!(
                        u64::from(sim.main_rng_mut_for_test().next_u32()),
                        draw.as_u64().unwrap(),
                        "{label}: supplied TypeSelect continuation"
                    );
                }
            }
            other => panic!("unsupported original history command {other}"),
        }
        if history.inputs.enslaved_voice_trace {
            for request in accepted_voice_requests {
                pending_voices.insert(
                    request["id"].as_u64().unwrap(),
                    request["sound_id"].as_i64().unwrap(),
                );
            }
            for (&id, &sound) in &pending_voices {
                assert_eq!(
                    sound,
                    step["queued_voices"][id.to_string()].as_i64().unwrap(),
                    "{label}: native queued voice{id}"
                );
            }
        }
        assert_navigation_boundary(&input, &sim, step, &label);
        assert_navigation_rng(&sim, &step["rng_after_hex"], &label);
        let mut continuation = sim.main_rng().clone();
        for draw in step["main_next_four"].as_array().unwrap() {
            assert_eq!(
                u64::from(continuation.next_u32()),
                draw.as_u64().unwrap(),
                "{label}: next raw Main continuation"
            );
        }
        for entity in sim.entities().values() {
            assert_eq!(
                (entity.veterancy.rank_cache(), entity.flashing.frames()),
                rank_cache[&entity.stable_id()],
                "{label}: navigation samples raw without announcing/promoting {}",
                entity.stable_id()
            );
        }
    }
    assert_eq!(
        sim.main_rng().native_state_hex(),
        history.rng_after_hex["main"],
        "{}: whole Main history",
        history.id
    );
    assert_eq!(
        sim.scenario_rng().native_state_hex(),
        history.rng_after_hex["scenario"],
        "{}: whole Scenario history",
        history.id
    );
    assert_eq!(
        sim.mapgen_rng().native_state_hex(),
        history.rng_after_hex["mapgen"],
        "{}: whole MapGen history",
        history.id
    );
    for &draw in &history.main_next_four {
        assert_eq!(
            sim.main_rng_mut_for_test().next_u32(),
            draw,
            "{}: final Main continuation",
            history.id
        );
    }
    category_steps
}

fn direction(value: &str) -> ObjectDirection {
    match value {
        "next" => ObjectDirection::Next,
        "previous" => ObjectDirection::Previous,
        other => panic!("unexpected native direction {other}"),
    }
}

fn fixture(inputs: &Inputs, selected: &[u64]) -> (Simulation, RuleSet) {

    let mut ini = String::new();
    if inputs.navigation_trace {

        ini.push_str("[AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n");
    }
    for (section, kind) in [
        ("InfantryTypes", "infantry"),
        ("VehicleTypes", "unit"),
        ("BuildingTypes", "building"),
    ] {
        writeln!(ini, "[{section}]").unwrap();
        for (index, actor) in inputs.actors.iter().filter(|a| a.kind == kind).enumerate() {
            writeln!(ini, "{index}=ACTOR{}", actor.id).unwrap();
        }
        if kind == "building" {
            writeln!(ini, "helper=DOCKBUILDING").unwrap();
        }
    }
    for actor in &inputs.actors {
        assert!(actor.voice_list.iter().all(|&id| id >= -1));
        assert!(
            actor
                .enslaved_voice_list
                .iter()
                .flatten()
                .all(|&id| id >= -1)
        );
        writeln!(
            ini,
            "[ACTOR{}]\nStrength={}\nCost={}\nSelectable={}\nIsSelectableCombatant={}\nPrimary={}\nVoiceSelect={}",
            actor.id,
            actor.strength,
            actor.cost,
            if actor.selectable { "yes" } else { "no" },
            if actor.is_selectable_combatant { "yes" } else { "no" },
            if actor.positive_primary_damage { "GUN" } else { "QUIETGUN" },
            actor.voice_list.iter().filter(|&&id| id >= 0).map(|id| format!("Sound{id}")).collect::<Vec<_>>().join(","),
        )
        .unwrap();
        if let Some(voices) = &actor.enslaved_voice_list {
            writeln!(
                ini,
                "VoiceSelectEnslaved={}",
                voices
                    .iter()
                    .filter(|&&id| id >= 0)
                    .map(|id| format!("Sound{id}"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
            .unwrap();
        }
    }
    ini.push_str(
        "[DOCKBUILDING]\nStrength=100\nFoundation=1x1\n[GUN]\nDamage=10\n[QUIETGUN]\nDamage=0\n",
    );

    let sound_names: Vec<String> = inputs
        .actors
        .iter()
        .flat_map(|actor| {
            actor
                .voice_list
                .iter()
                .chain(actor.enslaved_voice_list.iter().flatten())
        })
        .filter(|&&id| id >= 0)
        .map(|id| format!("Sound{id}"))
        .collect();
    let sound_names: Vec<&str> = sound_names.iter().map(String::as_str).collect();
    let mut rules = RuleSet::from_ini_with_sounds_for_test(&IniFile::from_str(&ini), &sound_names)
        .expect("native control types");
    for actor in &inputs.actors {
        let unbound = |voices: &[i64]| voices.contains(&-1);
        if unbound(&actor.voice_list) || actor.enslaved_voice_list.as_deref().is_some_and(unbound) {
            assert!(
                inputs.enslaved_voice_trace,
                "raw unresolved vectors require the declared native boundary"
            );
            let supplied_names = |voices: &[i64]| {
                voices
                    .iter()
                    .map(|&id| match id {
                        -1 => String::new(),
                        0.. => format!("Sound{id}"),
                        other => panic!("unsupported supplied sound index {other}"),
                    })
                    .collect()
            };

            rules.supply_selection_voice_vectors_for_test(
                &format!("ACTOR{}", actor.id),
                supplied_names(&actor.voice_list),
                supplied_names(actor.enslaved_voice_list.as_deref().unwrap_or_default()),
            );
        }
    }
    let mut sim = Simulation::with_seed(inputs.seed);
    let local = sim.intern("local");
    let other = sim.intern("other");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    sim.session_mut_for_test().set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(!inputs.house.campaign),
    );
    sim.houses_mut_for_test()
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let mut other_house = HouseState::new(other, 1, None, inputs.house.other_human, 0, 10);
    other_house.set_player_control_for_test(inputs.house.other_control);
    other_house.set_multiplay_passive_for_test(inputs.house.other_passive);
    sim.houses_mut_for_test().register(other_house);
    for actor in &inputs.actors {
        assert!(!actor.robot_offline && actor.techno_cast);
        let category = match actor.kind.as_str() {
            "infantry" => EntityCategory::Infantry,
            "unit" => EntityCategory::Unit,
            "building" => EntityCategory::Structure,
            other => panic!("unexpected native class {other}"),
        };
        let owner = match actor.owner.as_str() {
            "local" => local,
            "other" => other,
            other => panic!("unexpected native owner {other}"),
        };
        let type_ref = sim.intern(&format!("ACTOR{}", actor.id));
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            actor.id,
            0,
            0,
            0,
            0,
            owner,
            Health::new(actor.health),
            type_ref,
            category,
            0,
            5,
            false,
        );
        entity.lifecycle.set_object_alive_for_test(actor.alive);
        entity.lifecycle.set_in_limbo_for_test(actor.limbo);
        entity.set_in_playfield(actor.in_playfield);
        entity
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(actor.discovered);
        entity
            .seldom
            .selection
            .set_selected_for_test(selected.contains(&actor.id));
        if let Some(bits) = actor.veterancy_raw_bits {
            entity
                .veterancy
                .set_raw_for_test(crate::util::native_x87::NativeF32Bits::from_bits(bits));
        }
        entity.lift.set_swap_active_for_test(actor.locomotor_swap);
        if actor.mission_only {
            entity.seldom.mission_only.mark();
        }
        if actor.virtual_1d4 {
            entity.set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(
                999,
            ));
        }
        if actor.slave {
            *entity.seldom.slave =
                crate::sim::slave_manager::SlaveLink::for_test(Some(999), Vec::new());
        }
        if actor.bunker {
            entity
                .bunker
                .set_bunker_link_for_test(BunkerLink::Installed(999));
        }
        if actor.docked {
            entity.seldom.tether.set_for_test(Some(999));
        }
        let [x, y, z] = actor.coord;
        entity.position.put_location(DriveCoord { x, y, z });
        if actor.cell_building {
            let building_type = sim.intern("DOCKBUILDING");
            let mut building = GameEntity::new_at_frame_zero_for_test(
                1000 + actor.id,
                entity.position.rx(),
                entity.position.ry(),
                0,
                0,
                owner,
                Health::new(100),
                building_type,
                EntityCategory::Structure,
                0,
                0,
                false,
            );
            building.lifecycle.set_object_alive_for_test(true);
            building.lifecycle.set_in_limbo_for_test(false);
            sim.entities_mut_for_test().insert(building);
        }
        sim.entities_mut_for_test().insert(entity);
    }

    let layers = inputs
        .layers
        .each_ref()
        .map(|ids| ids.iter().flatten().copied().collect::<Vec<_>>());
    let mut state = serde_json::to_value(&sim).expect("serialize selection fixture");
    state["substrate"]["display"] = serde_json::to_value(&layers).unwrap();
    let mut sim: Simulation = serde_json::from_value(state).expect("retained display state");

    sim.initialize_random_number_system(inputs.seed as u32);
    *sim.mapgen_rng_mut_for_test() = crate::sim::rng::SimRng::new(inputs.seed);
    for (index, ids) in layers.iter().enumerate() {
        assert_eq!(
            sim.display_layers()
                .members(DisplayLayer::from_index(index as u8).unwrap()),
            ids
        );
    }
    (sim, rules)
}
