use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS};
use crate::rules::terrain_rules::LandType;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::bridge_test_evidence::{load_shrapnel as loaded_shrapnel, save_scene};
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::sim_state_access::rng_state;
use serde_json::{Value, json};

fn export_scene(scene: &HeadlessScenario, phase: &str) {
    let sim = scene.sim();
    let terrain = sim.resolved_terrain.as_ref().unwrap();
    let cells: Vec<Value> = (51..=67)
        .flat_map(|y| (111..=120).map(move |x| (x, y)))
        .filter_map(|(x, y)| {
            let cell = terrain.cell(x, y)?;
            Some(json!({
                "coord":[x,y], "tile":cell.final_tile_index,
                "subtile":cell.final_sub_tile, "level":cell.level,
                "slope":cell.slope_type, "land":cell.land_type,
                "base_land":cell.base_land_type,
                "zone_type":cell.zone_type,
                "bridge":cell.bridge_facts,
                "ground_walk_blocked":cell.ground_walk_blocked,
                "speed_costs":format!("{:?}",cell.speed_costs),
                "full_cell":format!("{cell:?}"),
            }))
        })
        .collect();
    let entities: Vec<Value> = sim
        .entities()
        .values()
        .filter(|e| (110..=121).contains(&e.position.rx()) && (50..=68).contains(&e.position.ry()))
        .map(|e| json!({"type":sim.resolve(e.type_ref()), "entity":e}))
        .collect();
    let result = json!({
        "phase":phase, "frame":sim.session.binary_frame(),
        "map_hash":format!("{:016x}",scene.map.ini.content_hash()),
        "rules_hash":format!("{:016x}",scene.runtime.resources.rules.simulation_config_hash()),
        "theater":scene.map.header.theater,
        "native_size":[scene.map.header.width,scene.map.header.height],
        "local_size":[scene.map.header.local_left,scene.map.header.local_top,scene.map.header.local_width,scene.map.header.local_height],
        "navigation":super::bridge_test_evidence::navigation_snapshot(
            sim.zone_grid.as_ref(), sim.resolved_terrain.as_ref(), sim.bridge_state.as_ref(), sim.overlay_grid.as_ref(), sim.session.binary_frame(), sim.session.tick(), phase, (51..=67).flat_map(|y| (111..=120).map(move |x| (x,y))),
        ),
        "cells":cells,"entities":entities,
        "rng":{"main":sim.main_rng,"scenario":sim.scenario_rng,"mapgen":sim.mapgen_rng},
    });
    if let Some(root) = std::env::var_os("JIMAO_LOW_BRIDGE_EXPORT") {
        let path = std::path::PathBuf::from(root).with_extension(format!("{phase}.json"));
        serde_json::to_writer_pretty(std::fs::File::create(path).unwrap(), &result).unwrap();
    }
    eprintln!(
        "SHRAPNEL_BOUNDARY {phase} frame{}",
        sim.session.binary_frame()
    );
}

#[test]
#[ignore = "requires the physical Shrapnel map and retail SNOW theater assets"]
fn retail_shrapnel_engineer_repairs_authored_water_gap() {
    let mut scene = loaded_shrapnel();
    let pristine = scene.sim().resolved_terrain.as_ref().unwrap().clone();
    export_scene(&scene, "loaded");
    for x in 114..=116 {
        let cell = scene
            .sim()
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(x, 59)
            .unwrap();
        assert_eq!(
            scene
                .sim()
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(x, 59)
                .overlay_id,
            Some(101)
        );
        assert_eq!(cell.land_type, LandType::Water.as_index());
        assert!(!cell.bridge_facts.has_structural_bridge());
    }
    let runtime = &mut scene.runtime;
    let hut = runtime
        .simulation
        .entities()
        .values()
        .find_map(|entity| {
            (runtime.simulation.resolve(entity.type_ref()) == "CABHUT"
                && (entity.position.rx(), entity.position.ry()) == (117, 56))
                .then_some(entity.stable_id())
        })
        .unwrap();
    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let engineer = runtime
        .simulation
        .spawn_object(
            "ENGINEER",
            &owner_name,
            117,
            55,
            0,
            &runtime.resources.rules,
        )
        .expect("ordinary Engineer placement on the hut's bank");
    let command = CommandEnvelope::new(
        owner,
        runtime.simulation.session.tick() + 1,
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: hut,
        },
    );
    export_scene(&scene, "before_command");
    let mut consumed = false;
    let mut approach_snapshot = None;
    for frame in 0..1200 {
        scene
            .runtime
            .advance_frame_for_tooling(
                if frame == 0 {
                    std::slice::from_ref(&command)
                } else {
                    &[]
                },
                SIM_TICK_MS,
            )
            .unwrap();
        if frame == 9 {
            approach_snapshot = Some(save_scene(&scene, "Shrapnel Engineer approaching hut"));
        }
        let actor = scene.sim().entities().get(engineer);
        if actor.is_none_or(|entity| !entity.lifecycle.object_alive()) {
            consumed = true;
            eprintln!("SHRAPNEL_ENGINEER consumed after {} frames", frame + 1);
            break;
        }
    }
    export_scene(&scene, "after_approach");
    assert!(
        consumed,
        "ordinary Engineer must physically enter and be consumed"
    );
    for x in 114..=116 {
        let cell = scene
            .sim()
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(x, 59)
            .unwrap();
        assert!(
            scene
                .sim()
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(x, 59)
                .overlay_id
                .is_some_and(|overlay| (83..=86).contains(&overlay))
        );
        assert_eq!(cell.land_type, LandType::Road.as_index());
        assert!(!cell.bridge_facts.has_structural_bridge());
    }
    let repaired_snapshot = save_scene(&scene, "Shrapnel low bridge repaired");
    cross_repaired_road(&mut scene);
    export_scene(&scene, "crossed");

    for (name, bytes) in [
        ("approach", approach_snapshot.unwrap()),
        ("repaired", repaired_snapshot),
    ] {
        let first = super::bridge_test_evidence::restored_retail(&scene, &pristine, &bytes);
        let mut second = super::bridge_test_evidence::restored_retail(&scene, &pristine, &bytes);
        scene.runtime.simulation = first;
        for frame in 0..120 {
            for _ in 0..2 {
                scene
                    .runtime
                    .advance_frame_for_tooling(&[], SIM_TICK_MS)
                    .unwrap();
                std::mem::swap(&mut scene.runtime.simulation, &mut second);
            }
            assert_eq!(
                scene.sim().state_hash(),
                second.state_hash(),
                "{name} restored frame{frame}"
            );
        }
        assert!(scene.sim().entities().get(engineer).is_none());
        for x in 114..=116 {
            let cell = scene
                .sim()
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(x, 59)
                .unwrap();
            assert_eq!(cell.land_type, LandType::Road.as_index());
            assert!(!cell.bridge_facts.has_structural_bridge());
        }
        cross_repaired_road(&mut scene);
    }
}

fn cross_repaired_road(scene: &mut HeadlessScenario) {
    let runtime = &mut scene.runtime;
    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let fv = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "FV",
            &owner_name,
            115,
            55,
            0,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary FV on the north road");
    let command = CommandEnvelope::new(
        owner,
        runtime.simulation.session.tick() + 1,
        Command::Move {
            entity_id: fv,
            target_rx: 115,
            target_ry: 63,
        },
    );
    let mut crossed_gap = false;
    for frame in 0..600 {
        runtime
            .advance_frame_for_tooling(
                if frame == 0 {
                    std::slice::from_ref(&command)
                } else {
                    &[]
                },
                SIM_TICK_MS,
            )
            .unwrap();
        let actor = runtime.simulation.entities().get(fv).unwrap();
        assert!(
            !actor.on_bridge(),
            "low road must not create raised-deck occupation"
        );
        assert!(actor.low_bridge_tube_state.is_none());
        crossed_gap |= (114..=116).contains(&actor.position.rx()) && actor.position.ry() == 59;
        if (actor.position.rx(), actor.position.ry()) == (115, 63)
            && crate::sim::movement::motion_query::is_moving(&actor) != Some(true)
        {
            assert!(crossed_gap, "the FV must physically cross the repaired row");
            assert_eq!(actor.position.exact_z_leptons(), Some(208));
            assert!(
                cell_objects(
                    &runtime.simulation.substrate.occupancy,
                    &runtime.simulation.terrain_objects,
                    (115, 63),
                    MovementLayer::Ground
                )
                .any(|object| object == crate::sim::occupancy::CellObjectMember::Entity(fv))
            );
            eprintln!("SHRAPNEL_FV crossed after {} frames", frame + 1);
            return;
        }
    }
    panic!("FV did not finish ordinary movement across the repaired low road");
}

fn assert_retained_naval_ship(
    sim: &crate::sim::world::Simulation,
    id: u64,
    native: &Value,
    initial_losses: u32,
) {
    use crate::sim::world::display_layers::DisplayLayer;
    let actor = sim.entities().get(id).unwrap();
    assert_eq!(
        actor.health.current(),
        native["health"].as_i64().unwrap() as i32
    );
    assert_eq!(actor.lifecycle.object_alive(), native["alive"] == 1);
    assert_eq!(actor.lifecycle.in_limbo(), native["limbo"] == 1);
    assert_eq!(actor.lifecycle.cell_marked(), native["marked"] == 1);
    assert_eq!(actor.sinking.is_active(), native["sinking"] == 1);
    assert_eq!(
        actor.seldom.in_logic_vector.is_member(),
        native["logic_registered"] == 1
    );
    assert_eq!(
        sim.logic_order()
            .iter()
            .filter(|&&member| member == id)
            .count(),
        native["logic_count"].as_u64().unwrap() as usize
    );
    assert_eq!(
        sim.display_layers().layer_of(id),
        DisplayLayer::from_index(native["layer"].as_u64().unwrap() as u8)
    );
    assert_eq!(
        sim.display_layers()
            .ordered_ids()
            .filter(|&&member| member == id)
            .count(),
        native["display_count"].as_u64().unwrap() as usize
    );
    assert_eq!(
        sim.substrate.pending_delete.contains_object(&id),
        native["deferred_is_self"].as_bool().unwrap()
    );
    let coord = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
    assert_eq!(
        json!([coord.x, coord.y]),
        json!([native["coord"][0], native["coord"][1]])
    );
    let loco = actor
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_ship_runtime())
        .and_then(|r| r.retained())
        .unwrap();
    let head = loco.head_to().unwrap();
    assert_eq!(json!([head.x, head.y, head.z]), native["head"]);
    assert!(loco.destination().is_none());
    assert_eq!(native["destination"], json!([0, 0, 0]));
    assert_eq!(
        sim.houses[&actor.owner()].stats().units_lost() - initial_losses,
        native["owner_losses"].as_u64().unwrap() as u32
    );
    assert_eq!(
        sim.resolved_terrain
            .as_ref()
            .unwrap()
            .cell(113, 59)
            .unwrap()
            .land_type,
        native["land"].as_u64().unwrap() as u8
    );
    assert_no_naval_cell_member(sim, id);
}

fn assert_no_naval_cell_member(sim: &crate::sim::world::Simulation, id: u64) {

    for x in 113..=117 {
        assert!(
            !cell_objects(
                &sim.substrate.occupancy,
                &sim.terrain_objects,
                (x, 59),
                MovementLayer::Ground
            )
            .any(|member| { member == crate::sim::occupancy::CellObjectMember::Entity(id) })
        );
    }
}

fn assert_naval_cleanup(
    sim: &crate::sim::world::Simulation,
    id: u64,
    owner: crate::sim::intern::InternedId,
    native: &Value,
    initial_losses: u32,
) {
    assert_eq!(
        sim.logic_order()
            .iter()
            .filter(|&&member| member == id)
            .count(),
        native["logic_count"].as_u64().unwrap() as usize
    );
    assert_eq!(
        sim.display_layers()
            .ordered_ids()
            .filter(|&&member| member == id)
            .count(),
        native["display_count"].as_u64().unwrap() as usize
    );
    assert!(sim.display_layers().layer_of(id).is_none());
    assert_eq!(native["layer"], -1);
    assert_eq!(
        sim.houses[&owner].stats().units_lost() - initial_losses,
        native["owner_losses"].as_u64().unwrap() as u32
    );
    assert!(!sim.entities().contains(id));
    assert!(!sim.substrate.pending_delete.contains_object(&id));
    assert_no_naval_cell_member(sim, id);
}
