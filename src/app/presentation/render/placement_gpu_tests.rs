use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::terrain::iso_to_screen;
use crate::render::batch::{BatchRenderer, InstanceBufferPool, SpriteInstance};
use crate::render::selection_overlay::{CenteredShapeStrip, placement_cell_draws};
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::terrain_draw_gpu_tests::{
    Gpu, assert_native_color_and_depth, camera, clear, encoded,
};
use crate::sim::production::{self, BuildingPlacementCell};
use crate::sim::world::{FrameEffects, TickLane};
use serde_json::Value;

fn ordinary_frame(
    scene: &mut crate::headless_scenario::HeadlessScenario,
    payload: Option<crate::sim::command::Command>,
) {
    let owner = scene.sim().session().current_house().unwrap();
    let commands: Vec<_> = payload
        .into_iter()
        .map(|payload| {
            crate::sim::command::CommandEnvelope::new(owner, scene.sim().session().tick(), payload)
        })
        .collect();
    scene
        .runtime
        .advance_frame(
            &commands,
            crate::app::types::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
}

fn paid_goldst(root: &std::path::Path) -> crate::headless_scenario::HeadlessScenario {
    use crate::sim::command::Command;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};
    let mut launch = crate::headless_scenario::battle_session(
        "GoldSt.mmx",
        &[
            (LaunchCountry::France, AiDifficulty::Easy),
            (LaunchCountry::America, AiDifficulty::Easy),
        ],
    );
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(3);
    launch.options.starting_credits = 50_000;
    launch.options.unit_count = 0;
    launch.options.tech_level = 10;
    launch.options.shroud = false;
    launch.options.fog_of_war = false;
    let mut scene =
        crate::headless_scenario::load_session(root, "GoldSt.mmx", 305419896, launch).unwrap();
    let owner = scene.sim().session().current_house().unwrap();
    let mcv = scene
        .sim()
        .entities()
        .iter_sorted()
        .find_map(|(id, entity)| {
            (entity.owner() == owner && scene.sim().interner().resolve(entity.type_ref()) == "AMCV")
                .then_some(id)
        })
        .expect("normal starting MCV");
    for frame in 0..1600 {
        let payload = match frame {
            0 => Some(Command::Move {
                entity_id: mcv,
                target_rx: 108,
                target_ry: 30,
            }),
            300 => {
                let entity = scene.sim().entities().get(mcv).unwrap();
                assert_eq!((entity.position.rx(), entity.position.ry()), (108, 30));
                Some(Command::DeployMcv { entity_id: mcv })
            }
            400 => Some(Command::QueueProduction {
                type_id: scene.sim().interner().get("GAPOWR").unwrap(),
            }),
            _ => None,
        };
        ordinary_frame(&mut scene, payload);
    }
    assert_eq!(scene.map.header.theater, "URBAN");
    let sim = scene.sim();
    let rules = &scene.runtime.resources.rules;
    let owner_name = sim.interner().resolve(owner);
    let held = production::ready_building_entity_for_owner(
        sim,
        rules,
        owner,
        sim.interner().get("GAPOWR").unwrap(),
    )
    .expect("ordinary paid completion");
    assert!(sim.entities().get(held).unwrap().lifecycle.in_limbo());
    assert_eq!(production::credits_for_owner(sim, owner_name), 49_200);
    assert!(sim.entities().values().any(|entity| {
        entity.owner() == owner
            && sim.interner().resolve(entity.type_ref()) == "GACNST"
            && (entity.position.rx(), entity.position.ry()) == (107, 29)
    }));
    scene
}

fn paid_refinery_centering_and_free_unit(
    scene: &mut crate::headless_scenario::HeadlessScenario,
    centering: &Value,
) {
    use crate::rules::foundation::placement_origin_at_cursor;
    use crate::sim::command::Command;
    let owner = scene.sim().session().current_house().unwrap();
    let power = scene.sim().interner().get("GAPOWR").unwrap();
    let power_origin = placement_origin_at_cursor("2x2", (110, 33));
    ordinary_frame(
        scene,
        Some(Command::PlaceReadyBuilding {
            type_id: power,
            rx: power_origin.0,
            ry: power_origin.1,
        }),
    );

    for _ in 0..200 {
        ordinary_frame(scene, None);
    }
    let name = centering["building"]["name"].as_str().unwrap();
    let refinery = scene.sim().interner().get(name).unwrap();
    let rules = &scene.runtime.resources.rules;
    let foundation = rules.object(name).unwrap().foundation.clone();
    let selector = match &foundation {
        crate::rules::foundation::Foundation::Stock(index) => *index,
        _ => panic!("retail fixture must retain a stock foundation"),
    };
    assert_eq!(selector, 12);
    assert_eq!(rules.building_free_unit(name), Some("CMIN"));
    assert_eq!(
        serde_json::json!(foundation.cell_offsets().collect::<Vec<_>>()),
        centering["building"]["offsets"]
    );
    ordinary_frame(scene, Some(Command::QueueProduction { type_id: refinery }));
    let ready = |scene: &crate::headless_scenario::HeadlessScenario| {
        production::ready_building_entity_for_owner(
            scene.sim(),
            &scene.runtime.resources.rules,
            owner,
            refinery,
        )
    };
    for _ in 0..4096 {
        if ready(scene).is_some() {
            break;
        }
        ordinary_frame(scene, None);
    }
    let held = ready(scene).expect("normal paid refinery completion");
    assert_eq!(
        production::credits_for_owner(scene.sim(), scene.sim().interner().resolve(owner)),
        47_200
    );
    let miners = |scene: &crate::headless_scenario::HeadlessScenario| {
        scene
            .sim()
            .entities()
            .iter_sorted()
            .filter_map(|(id, entity)| {
                (entity.owner() == owner
                    && scene.sim().interner().resolve(entity.type_ref()) == "CMIN")
                    .then_some(id)
            })
            .collect::<Vec<_>>()
    };
    assert!(
        miners(scene).is_empty(),
        "limbo paid refinery has no opening miner"
    );
    let preview = |scene: &crate::headless_scenario::HeadlessScenario, cursor| {
        let origin = foundation.placement_origin_at_cursor(cursor);
        production::placement_preview_for_owner_with_overlays(
            scene.sim(),
            &scene.runtime.resources.rules,
            scene.sim().interner().resolve(owner),
            name,
            origin.0,
            origin.1,
            Some(scene.runtime.resources.rules.overlay_registry()),
        )
        .unwrap()
    };
    let before = scene.sim().state_hash();
    for step in centering["lifecycle"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .take(2)
    {
        let center = &step["output"]["center"];
        let current = preview(
            scene,
            (
                center[0].as_u64().unwrap() as u16,
                center[1].as_u64().unwrap() as u16,
            ),
        );
        let mut coords: Vec<_> = current.cells.iter().map(|cell| cell.coord).collect();
        coords.sort();
        assert_eq!(serde_json::json!(coords), step["output"]["marked"]);
    }
    assert_eq!(
        scene.sim().state_hash(),
        before,
        "moving markers cannot change simulation/RNG"
    );

    let refused = preview(scene, (106, 34));
    assert!(!refused.valid);
    assert!(
        refused.in_build_area && refused.foundation_visible,
        "blocked footprint must pass the independent input gates: {refused:?}"
    );
    ordinary_frame(
        scene,
        Some(Command::PlaceReadyBuilding {
            type_id: refinery,
            rx: refused.rx,
            ry: refused.ry,
        }),
    );
    assert_eq!(ready(scene), Some(held));
    assert!(
        scene
            .sim()
            .entities()
            .get(held)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert!(miners(scene).is_empty());

    let clear = preview(scene, (113, 35));
    assert_eq!((clear.rx, clear.ry), (112, 34));
    assert!(clear.valid);
    assert_eq!(clear.cells.len(), 12);
    assert!(
        clear
            .cells
            .iter()
            .all(|cell| cell.valid && cell.level == 6 && cell.slope == 0)
    );
    ordinary_frame(
        scene,
        Some(Command::PlaceReadyBuilding {
            type_id: refinery,
            rx: clear.rx,
            ry: clear.ry,
        }),
    );
    let placed = scene.sim().entities().get(held).unwrap();
    assert!(!placed.lifecycle.in_limbo());
    assert_eq!((placed.position.rx(), placed.position.ry()), (112, 34));
    for cell in &clear.cells {
        assert_eq!(
            scene.sim().occupancy().first_building_on_layer(
                cell.coord.0,
                cell.coord.1,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            ),
            Some(held),
            "same paid parent occupies {:?}",
            cell.coord
        );
    }
    for _ in 0..512 {
        if !miners(scene).is_empty() {
            break;
        }
        ordinary_frame(scene, None);
    }
    let opening_miners = miners(scene);
    assert_eq!(
        opening_miners.len(),
        1,
        "normal GrandOpening produces one CMIN"
    );
    for _ in 0..128 {
        ordinary_frame(scene, None);
    }
    assert_eq!(
        miners(scene),
        opening_miners,
        "completion never duplicates the free unit"
    );
    assert_eq!(
        production::credits_for_owner(scene.sim(), scene.sim().interner().resolve(owner)),
        47_200
    );
    assert!(
        ready(scene).is_none(),
        "success consumes the existing held product"
    );
}
