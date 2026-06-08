use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::spawn::spawn_anim_at_world;
use crate::sim::anim_class::{AnimClassSpawnDescriptor, AnimObject};
use crate::sim::rng::SimRng;
use crate::sim::world::FrameEffects;
use crate::sim::world::intern_rule_type_ids;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::hash::Hasher;

fn rules_from_corpus(native: &Value) -> RuleSet {
    rules_from_corpus_with(native, "", "")
}

fn rules_from_corpus_with(native: &Value, extra: &str, rules: &str) -> RuleSet {

    let mut text = String::new();
    for (name, section) in native["lexical_art"].as_object().unwrap() {
        text.push_str(&format!("[{name}]\n"));
        for (key, value) in section.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
        if name == "FLAMEGUY" {
            text.push_str(extra);
        }
    }
    let art_ini = IniFile::from_str(&text);
    let rows = native["rows"].as_array().unwrap();
    let animations = rows[0]["reader"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, row)| format!("{i}={}\n", row["name"].as_str().unwrap()))
        .collect::<String>();
    let splashes = rows[0]["splash_list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect::<Vec<_>>()
        .join(",");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[Animations]\n{animations}[CombatDamage]\nSplashList={splashes}\n{rules}"
        )),
        &art_ini,
    )
    .unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for row in rows[0]["reader"].as_array().unwrap() {
        if row["image_present"] == true {
            art.bind_anim_frame_count_for_test(
                row["name"].as_str().unwrap(),
                row["raw_frames"].as_i64().unwrap() as i32,
            );
        }
    }
    rules.install_art_fixture(art);
    rules
}

fn xy(row: &Value) -> (u16, u16) {
    (
        row["xy"][0].as_u64().unwrap() as u16,
        row["xy"][1].as_u64().unwrap() as u16,
    )
}

fn scene(rules: &RuleSet, input: &Value) -> (Simulation, AnimId) {
    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap_or(1));
    sim.session.game_options_mut_for_test().game_speed = 4;
    sim.session.set_map_width_for_test(48);
    sim.session.set_map_height_for_test(48);

    let cells = (0..64)
        .flat_map(|y| (0..64).map(move |x| test_flat_cell(x, y)))
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(64, 64, cells));
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
        base: 48,
        off_fc: 0,
        off_100: 0,
        off_104: 48,
        off_108: 48,
    }));
    sim.set_playfield_size_height_for_test(Some(48));
    if input["blocked"] == true {
        for y in 16..=48 {
            for x in 16..=48 {
                sim.substrate.raw_cell_occupation.mark_ground(x, y, 0xE0);
            }
        }
    }
    for row in input["cells"].as_array().into_iter().flatten() {
        let (x, y) = xy(row);
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .unwrap();
        if let Some(land) = row["land"].as_u64() {
            cell.land_type = land as u8;
        }
        if let Some(level) = row["level"].as_i64() {
            cell.level = level as u8;
        }
        if let Some(flags) = row["flags"].as_u64() {
            cell.bridge_facts.raw_flags = flags as u32;
        }
        if let Some(bits) = row["ground_occupation"].as_u64() {
            sim.substrate
                .raw_cell_occupation
                .mark_ground(x, y, bits as u8);
        }
        if let Some(bits) = row["alt_occupation"].as_u64() {
            sim.substrate
                .raw_cell_occupation
                .mark_deck(x, y, bits as u8);
        }
    }
    let coord = AnimWorldCoord {
        x: 32 * 256 + 128,
        y: 32 * 256 + 128,
        z: input["z"].as_i64().unwrap_or(0) as i32,
    };
    let ty = sim.interner.intern("FLAMEGUY");
    let (rx, ry, sx, sy, z) = coord.to_cell_sub_z();
    if let Some(hex) = input["scenario_before_constructor"].as_str() {
        *sim.scenario_rng = SimRng::from_native_state_hex_for_test(hex);
    }
    let id = spawn_anim_at_world(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        AnimClassSpawnDescriptor {
            draw_flags: 0x600,
            ..AnimClassSpawnDescriptor::new(ty, rx, ry, sx, sy, z)
        },
        coord,
    )
    .expect("reader-bound FLAMEGUY constructor");
    (sim, id)
}

fn state(sim: &Simulation, id: AnimId) -> Value {
    let anim = sim.anim(id).unwrap();
    let runner = anim.flaming_guy.clone().unwrap_or_default();
    let destination = runner
        .destination
        .unwrap_or(AnimWorldCoord { x: 0, y: 0, z: 0 });
    json!({
        "location": [anim.world_coord.x, anim.world_coord.y, anim.world_coord.z],
        "destination": [destination.x, destination.y, destination.z],
        "frame": anim.runtime.current_frame,
        "rate": anim.runtime.rate_reload,
        "step": anim.runtime.frame_step,
        "timer_start": anim.runtime.frame_timer.start_frame(),
        "timer_duration": anim.runtime.frame_timer.duration(),
        "retries": runner.retries,
        "falling": runner.fall.falling(),
        "fall_rate": runner.fall.rate(),
        "expired": runner.expired,
        "alive": !sim.substrate.pending_delete.contains_object(&id),
        "inactive": anim.runtime.inactive,
        "first_ai": anim.runtime.first_ai_guard,
        "in_logic": sim.logic_order().contains(&id),
    })
}

fn compare_state(actual: &Value, expected: &Value, label: &str) {
    for (key, value) in actual.as_object().unwrap() {
        assert_eq!(value, &expected[key], "{label}: {key}");
    }
}

fn visit(sim: &mut Simulation, rules: &RuleSet, id: AnimId, frame: u32) {
    sim.session.set_binary_frame_for_test(frame);
    sim.visit_anim(id, rules, None, &mut FrameEffects::default())
        .unwrap();
}

fn anim_hash(anim: &AnimObject) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    anim.hash_before_display(&mut hasher);
    hasher.finish()
}

#[test]
#[ignore = "slow; CI runs it"]
fn stock_oil_derrick_death_weapon_produces_a_running_flameguy_in_master_frames() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::TickLane;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    rules.bind_scheduler_anim_assets(
        &rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.clone())
            .collect::<Vec<_>>(),
        &assets,
        "TEM",
        "TEMPERATE",
    );
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    assert_eq!(
        rules.object("CAOILD").unwrap().death_weapon.as_deref(),
        Some("OilExplosion")
    );
    assert_eq!(
        rules.weapon("OilExplosion").unwrap().warhead.as_deref(),
        Some("OilExplosionWH")
    );
    assert_eq!(rules.warhead("OilExplosionWH").unwrap().inf_death, 4);
    assert_eq!(rules.general.infantry_death_anim(4), Some("FLAMEGUY"));
    let runner = rules.art().anim_runtime_config("FLAMEGUY").unwrap();
    assert!(runner.is_flaming_guy && runner.running_frames > 0);

    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 2466, 64);

    let opponent = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&opponent)
        .unwrap()
        .set_is_human_for_test(true);
    sim.houses
        .get_mut(&opponent)
        .unwrap()
        .set_player_control_for_test(true);
    *sim.fog = crate::sim::vision::FogState::new(64, 64);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.resolve_rule_animation_lists(&rules);
    let planter = sim
        .spawn_object("TANY", "Americans", 30, 32, 0, &rules)
        .unwrap();
    let oil = sim
        .spawn_object("CAOILD", "Russians", 32, 32, 0, &rules)
        .unwrap();
    let infantry = sim
        .spawn_object("E1", "Americans", 31, 32, 0, &rules)
        .unwrap();
    for (house, x, y) in [("Americans", 4, 4), ("Russians", 58, 58)] {
        sim.spawn_object("TRUCKA", house, x, y, 0, &rules).unwrap();
    }
    let owner = sim.substrate.entities.get(planter).unwrap().owner();
    sim.session.set_current_house_for_test(Some(owner));
    sim.fog.mark_visible_for_owner(owner, 32, 32);
    sim.queue_command(CommandEnvelope::new(
        owner,
        1,
        Command::Attack {
            attacker_id: planter,
            target_id: oil,
        },
    ));
    let mut first_runner = None;
    let mut moved = false;
    for _ in 0..2400 {
        let commands = sim.take_due_commands();
        let output = sim
            .advance_app_frame(
                &commands,
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary oil combat frame");
        assert!(output.tick.frame_committed);
        if first_runner.is_none() {
            first_runner = sim.anims().find_map(|(id, anim)| {
                (sim.interner.resolve(anim.type_id()) == "FLAMEGUY")
                    .then_some((*id, anim.world_coord))
            });
        }
        if let Some((id, origin)) = first_runner {
            if let Some(anim) = sim.anim(id) {
                moved |= anim.world_coord != origin;
            } else if moved {
                break;
            }
        }
    }
    let actor_state = |id| {
        sim.substrate.entities.get(id).map(|actor| {
            (
                actor.health.current(),
                actor.lifecycle.object_alive(),
                format!("{:?}", actor.attack_target),
            )
        })
    };
    let (id, _) = first_runner.unwrap_or_else(|| {
        panic!(
            "stock OilExplosion must create FLAMEGUY: planter {:?}, oil {:?}, infantry {:?}",
            actor_state(planter),
            actor_state(oil),
            actor_state(infantry),
        )
    });
    assert!(
        sim.substrate
            .entities
            .get(oil)
            .is_none_or(|e| !e.lifecycle.object_alive())
    );
    assert!(
        sim.substrate
            .entities
            .get(infantry)
            .is_none_or(|e| !e.lifecycle.object_alive())
    );
    assert!(
        moved,
        "the ordinary LogicVector must move its retained FLAMEGUY"
    );
    assert!(
        sim.anim(id).is_none(),
        "the runner must naturally expire and drain"
    );
}
