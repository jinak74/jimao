use super::Simulation;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::rng::{SimRng, trace_draws};
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::selection_voice::attack_voice_request;
use crate::sim::world::selection_voice::deploy_voice_request;
use crate::sim::world::selection_voice::order_voice_request;
use crate::sim::world::selection_voice::selection_voice_request;
use crate::sim::world::selection_voice::voice_request_from_list;
use crate::sim::world::sim_state_access::install_control_grants;
use crate::sim::world::sim_state_access::install_network_timing;
use crate::sim::world::sim_state_access::install_session_mode;
use crate::sim::world::world_orders::house_is_human_player;

#[test]
fn delegated_voice_follows_the_local_source_without_changing_the_shared_hash() {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::scenario_session::ScenarioGameMode;

    let (mut sim, rules, actor) = scene_with_input(
        "VoiceSelect=Move\nVoiceMove=Move\nVoiceAttack=Attack\nVoiceDeploy=Enter\n",
        &serde_json::json!({"actor_owner": "other"}),
    );
    install_session_mode(&mut sim.session, &mut sim.mapgen_rng, ScenarioGameMode::Lan);
    install_network_timing(&mut sim.session, 10);
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
    sim.session
        .install_shared_house_sources(vec![0, 0], Some(0));
    install_control_grants(
        &mut sim.session,
        &sim.houses,
        vec![ControlGrant {
            source: 0,
            house: 1,
            level: ControlGrantLevel::UnitsOnly,
        }],
    )
    .unwrap();
    let shared = sim.state_hash();

    let (selected, draws) = trace_draws(|| {
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((selected, draws.len()), (Some("Move"), 1));
    let (moving, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceMove",
            None,
            true,
        )
    });
    assert_eq!((moving, draws.len()), (Some("Move"), 1));
    let (attacking, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceAttack",
            None,
            true,
        )
    });
    assert_eq!((attacking, draws.len()), (Some("Attack"), 1));
    let (deploying, draws) = trace_draws(|| {
        deploy_voice_request(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((deploying, draws.len()), (Some("Enter"), 0));
    assert_eq!(sim.state_hash(), shared);

    sim.session
        .install_shared_house_sources(vec![0, 0], Some(1));
    let (selected, draws) = trace_draws(|| {
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((selected, draws.len()), (None, 0));
    let (moving, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceMove",
            None,
            true,
        )
    });
    assert_eq!((moving, draws.len()), (None, 1));
    assert_eq!(
        deploy_voice_request(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
            actor,
            true
        ),
        None
    );
    assert_eq!(sim.state_hash(), shared);

    let neutral = sim.interner.get("Other").unwrap();
    sim.houses
        .get_mut(&neutral)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    let (selected, draws) = trace_draws(|| {
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((selected, draws.len()), (None, 1));
}

fn scene(body: &str) -> (Simulation, RuleSet, u64) {
    scene_with_input(body, &serde_json::json!({}))
}

fn scene_with_input(body: &str, input: &serde_json::Value) -> (Simulation, RuleSet, u64) {
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nStrength=100\n{body}"
    ));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    let native_sounds: String = input["voice_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_i64().filter(|id| *id >= 0))
        .enumerate()
        .map(|(index, id)| format!("Native{index}=Sound{id}\n"))
        .collect();
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(&format!(
        "[SoundList]\n0=Move\n1=Enter\n2=Capture\n3=Harvest\n4=Attack\n5=Special\n{native_sounds}"
    )));
    rules.bind_type_sound_references(&ini, &sounds);
    scene_for_rules(
        rules,
        input,
        "ENGINEER",
        crate::map::entities::EntityCategory::Infantry,
    )
}

fn scene_for_rules(
    rules: RuleSet,
    input: &serde_json::Value,
    type_name: &str,
    category: crate::map::entities::EntityCategory,
) -> (Simulation, RuleSet, u64) {
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap_or(1));
    let local = sim.interner.intern("Local");
    let other = sim.interner.intern("Other");
    let actor_owner = match input["actor_owner"].as_str().unwrap_or("local") {
        "local" => local,
        "other" => other,
        other => panic!("unknown native actor owner {other}"),
    };
    let type_ref = sim.interner.intern(type_name);
    sim.session.set_current_house_for_test(Some(local));
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            input["mode"].as_u64().unwrap_or(1) != 0,
        ),
    );
    sim.houses
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let mut other_house = HouseState::new(
        other,
        1,
        None,
        input["other_human"].as_bool().unwrap_or(false),
        0,
        10,
    );
    other_house
        .set_player_control_for_test(input["other_player_control"].as_bool().unwrap_or(false));
    sim.houses.register(other_house);
    let id = 1;
    sim.substrate
        .entities
        .insert(GameEntity::new_at_frame_zero_for_test(
            id,
            0,
            0,
            0,
            0,
            actor_owner,
            Health::new(rules.object(type_name).unwrap().strength),
            type_ref,
            category,
            0,
            5,
            false,
        ));
    (sim, rules, id)
}

fn move_control_rules(corpus: &serde_json::Value, reader_case: &str) -> RuleSet {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::test_fixture::ini_sections;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n",
    ));
    for row in corpus["readers"]["layers"].as_array().unwrap() {
        if row["absent"] != true {
            layers.push(RulesLayerKind::Scenario, ini_sections(&row["selected"]));
        }
    }
    if reader_case != "stock" {
        let mut found = false;
        for row in corpus["readers"]["retained_controls"].as_array().unwrap() {
            layers.push(
                RulesLayerKind::Scenario,
                ini_sections(&row["input"]["sections"]),
            );
            if row["name"] == reader_case {
                found = true;
                break;
            }
        }
        assert!(found, "native raw reader history {reader_case}");
    }
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let sounds = SoundRegistry::from_ini(&ini_sections(&corpus["readers"]["sound"]["selected"]));
    rules.bind_type_sound_references(processed.ini(), &sounds);
    rules
}

fn assert_move_voice_request(corpus: &serde_json::Value, row: &serde_json::Value, rules: RuleSet) {
    let label = row["name"].as_str().unwrap();
    let input = &row["input"];
    let output = &row["output"];
    let sound_name = |index: i64| {
        corpus["readers"]["sound"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|sound| sound["fixture_index"] == index)
            .unwrap()["name"]
            .as_str()
            .unwrap()
    };
    let voices: Vec<_> = input["voice_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|index| sound_name(index.as_i64().unwrap()).to_owned())
        .collect();
    assert_eq!(
        rules.object("MTNK").unwrap().voice_move(),
        voices,
        "{label}"
    );
    let (mut sim, rules, actor) = scene_for_rules(
        rules,
        input,
        "MTNK",
        crate::map::entities::EntityCategory::Unit,
    );

    *sim.main_rng =
        SimRng::from_native_state_hex_for_test(output["main_before_hex"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(output["scenario_before_hex"].as_str().unwrap());
    *sim.mapgen_rng =
        SimRng::from_native_state_hex_for_test(output["mapgen_before_hex"].as_str().unwrap());
    let enabled = input["voices_enabled"].as_bool().unwrap();
    let entry = input["caller_entry"].as_str().unwrap();
    let field = match entry {
        "0x006FFBE0" | "0x00708FC0" => "VoiceMove",
        "0x00709020" => "VoiceEnter",
        "0x00708DC0" => "VoiceCapture",
        "0x00709060" => "VoiceHarvest",
        other => panic!("unhandled native order voice {other}"),
    };
    let human = house_is_human_player(
        &sim.session,
        &sim.houses,
        sim.entities().get(actor).unwrap().owner(),
    );
    let world = sim.state_hash();
    let (request, draws) = trace_draws(|| {
        if entry == "0x00708FC0" && !enabled {

            voice_request_from_list(
                &mut sim.main_rng,
                rules.object("MTNK").unwrap().voice_move(),
                enabled,
                human,
            )
        } else {
            order_voice_request(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.main_rng,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &rules,
                actor,
                field,
                None,
                enabled,
            )
        }
    });
    let queued = request.map_or_else(
        || output["queued_voice_before"].as_i64().unwrap(),
        |name| {
            corpus["readers"]["sound"]["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|sound| sound["name"] == name)
                .expect("queued name belongs to the fixed native catalog")["fixture_index"]
                .as_i64()
                .unwrap()
        },
    );
    assert_eq!(
        queued, output["queued_voice_after"],
        "{label}: native request"
    );
    assert_eq!(
        serde_json::json!(draws.iter().map(|draw| &draw["value"]).collect::<Vec<_>>()),
        output["main_draws"],
        "{label}: raw draw count/order"
    );
    for (stream, actual, key) in [
        ("main", sim.main_rng.native_state_hex(), "main_after_hex"),
        (
            "scenario",
            sim.scenario_rng.native_state_hex(),
            "scenario_after_hex",
        ),
        (
            "mapgen",
            sim.mapgen_rng.native_state_hex(),
            "mapgen_after_hex",
        ),
    ] {
        assert_eq!(
            actual,
            output[key].as_str().unwrap(),
            "{label}: full {stream}"
        );
    }
    assert_eq!(
        sim.state_hash(),
        world,
        "{label}: voice has no world effect"
    );
    for expected in output["main_next_four"].as_array().unwrap() {
        assert_eq!(
            u64::from(sim.main_rng.next_u32()),
            expected.as_u64().unwrap(),
            "{label}"
        );
    }
}

fn attack_control_rules(corpus: &serde_json::Value, input: &serde_json::Value) -> RuleSet {
    use std::collections::BTreeMap;

    let names: BTreeMap<_, _> = corpus["readers"]["sound"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["fixture_index"].as_i64().unwrap(),
                row["name"].as_str().unwrap(),
            )
        })
        .collect();
    let mut catalog = String::from("[SoundList]\n");
    for (index, name) in &names {
        catalog.push_str(&format!("{index}={name}\n"));
    }
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(&catalog));
    let type_name = input["type_name"].as_str().unwrap();
    let voices = input["voice_ids"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|id| names.get(&id.as_i64().unwrap()).copied())
        .collect::<Vec<_>>()
        .join(",");
    let mut body = format!("[VehicleTypes]\n0={type_name}\n");
    if type_name != "MTNK" {
        body.push_str("1=MTNK\n[MTNK]\nStrength=300\n");
    }
    body.push_str(&format!(
        "[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=750\n\
         [{type_name}]\nStrength=300\nVoiceAttack={voices}\n"
    ));
    for (key, id) in [
        "VoicePrimaryWeaponAttack",
        "VoicePrimaryEliteWeaponAttack",
        "VoiceSecondaryWeaponAttack",
        "VoiceSecondaryEliteWeaponAttack",
    ]
    .into_iter()
    .zip(input["weapon_voice_slots"].as_array().unwrap())
    {
        if let Some(name) = names.get(&id.as_i64().unwrap()) {
            body.push_str(&format!("{key}={name}\n"));
        }
    }
    if input["null_weapon"] != true {
        body.push_str("Primary=VOICE_CONTROL\n");
    }
    match input["selector_boundary"].as_i64() {
        Some(1) => {

            body.push_str("TurretCount=1\nWeaponCount=2\nWeapon1=VOICE_CONTROL\n");
        }
        Some(-1) => body.push_str("DeployFire=yes\nDeployFireWeapon=-1\n"),
        None | Some(0) => {}
        other => panic!("unhandled native selector boundary {other:?}"),
    }
    body.push_str(&format!(
        "[VOICE_CONTROL]\nDamage={}\nAmbientDamage={}\nProjectile=VOICE_PROJECTILE\n",
        input["damage"].as_i64().unwrap(),
        input["ambient_damage"].as_i64().unwrap(),
    ));
    if input["missing_warhead"] != true {
        body.push_str("Warhead=VOICE_WARHEAD\n[VOICE_WARHEAD]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n");
    }
    body.push_str("[VOICE_PROJECTILE]\nAG=yes\nAA=yes\n");
    if let Some(name) = names.get(&input["voice_ifv_repair"].as_i64().unwrap()) {
        body.push_str(&format!("[AudioVisual]\nVoiceIFVRepair={name}\n"));
    }
    let ini = IniFile::from_str(&body);
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_sound_references(&ini, &sounds);
    rules
}

#[test]
fn disabled_order_voice_rejects_before_move_or_fallback_is_reached() {
    let (mut sim, rules, id) = scene("VoiceMove=Move\n");
    for field in [
        "VoiceMove",
        "VoiceAttack",
        "VoiceCapture",
        "VoiceEnter",
        "VoiceHarvest",
    ] {
        let before = sim.main_rng.native_state_hex();
        let (sound, draws) = trace_draws(|| {
            order_voice_request(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.main_rng,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &rules,
                id,
                field,
                None,
                false,
            )
        });
        assert_eq!(sound, None, "{field}");
        assert!(draws.is_empty(), "{field}");
        assert_eq!(sim.main_rng.native_state_hex(), before, "{field}");
    }
}

#[test]
fn ares_firing_voice_tiers_fall_through() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::util::native_x87::NativeF32Bits;
    let (mut sim, rules, actor) = scene(
        "Primary=Gun\nVoicePrimaryWeaponAttack=Special\nVoiceAttack=Attack\n\
         [Gun]\nDamage=10\nWarhead=AP\n[AP]\nVerses=100%\n",
    );
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .veterancy
        .set_raw_for_test(NativeF32Bits::from_bits(2.0f32.to_bits()));
    let main = sim.main_rng.native_state_hex();
    assert_eq!(
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceAttack",
            None,
            true
        ),
        Some("Special")
    );
    assert_eq!(sim.main_rng.native_state_hex(), main);
}
