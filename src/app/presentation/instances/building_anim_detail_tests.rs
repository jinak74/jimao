use super::*;
use crate::app::presentation::detail::DetailState;
use crate::app::presentation::instances::{DisplayEffectInputs, build_display_effect_instances};
use crate::app::presentation::render::draw_plan_lowering::lower_object_instances;
use crate::assets::shp_file::ShpFile;
use crate::headless_scenario::HeadlessScenario;
use crate::map::lighting::CellLightGrid;
use crate::render::sprite_atlas::{ShpSpriteEntry, SpriteAtlas};
use crate::sim::world::{FrameEffects, TickLane};
use crate::skirmish_launch::LaunchCountry;
use std::cell::RefCell;
use std::path::Path;

const OWNER: &str = "DetailPlant";

fn step(scene: &mut HeadlessScenario) {
    let output = scene
        .runtime
        .advance_frame(
            &[],
            crate::app::types::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("ordinary bound frame");
    assert!(
        output.tick.frame_committed,
        "the retail scene keeps running"
    );
}

fn slot(scene: &HeadlessScenario, plant: u64) -> u64 {
    scene
        .sim()
        .entities()
        .get(plant)
        .unwrap()
        .building_art
        .anim_slots()[3]
        .expect("ordinary GAPOWR has its ActiveAnim3")
}

fn scene(root: &Path) -> (HeadlessScenario, u64) {
    let mut launch = crate::headless_scenario::battle_session("XMP03T4.MAP", &[]);
    launch.options.shroud = false;
    launch.options.fog_of_war = false;
    launch.options.unit_count = 0;
    let mut scene = crate::headless_scenario::load_session(root, "XMP03T4.MAP", 0x422C_70, launch)
        .expect("physical XMP03T4 with bound Rules, ART and terrain");
    scene.add_human_house(OWNER, LaunchCountry::America);
    let candidates = {
        let sim = scene.sim();
        let terrain = sim.resolved_terrain().unwrap();
        let bounds = sim.playfield_bounds().unwrap();
        let offsets = scene
            .runtime
            .resources
            .rules
            .object("GAPOWR")
            .unwrap()
            .foundation
            .cell_offsets()
            .collect::<Vec<_>>();
        terrain
            .cells()
            .iter()
            .filter(|cell| {
                offsets.iter().all(|&(dx, dy)| {
                    let x = i32::from(cell.rx) + i32::from(dx);
                    let y = i32::from(cell.ry) + i32::from(dy);
                    crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                        (x, y),
                        Some(bounds),
                        Some(terrain),
                    ) && terrain
                        .cell(x as u16, y as u16)
                        .is_some_and(|tile| tile.level == cell.level && tile.slope_type == 0)
                }) && sim.entities().values().all(|entity| {
                    i32::from(entity.position.rx()).abs_diff(i32::from(cell.rx)) > 5
                        || i32::from(entity.position.ry()).abs_diff(i32::from(cell.ry)) > 5
                })
            })
            .map(|cell| (cell.rx, cell.ry))
            .collect::<Vec<_>>()
    };

    let plant = candidates
        .into_iter()
        .find_map(|(x, y)| {
            scene.runtime.simulation.spawn_object_with_map_overlays(
                "GAPOWR",
                OWNER,
                x,
                y,
                0,
                &scene.runtime.resources.rules,
            )
        })
        .expect("a clear physical foundation admits the stock power plant");
    let placed = slot(&scene, plant);

    step(&mut scene);
    let settled = slot(&scene, plant);
    if placed != settled {
        assert!(scene.sim().anim(placed).is_none());
    }
    assert_eq!(
        scene
            .sim()
            .building_operational_state(plant, &scene.runtime.resources.rules),
        Some(true)
    );
    (scene, plant)
}

fn emit(
    scene: &HeadlessScenario,
    plant: u64,
    atlas: &SpriteAtlas,
    detail: &RefCell<DetailState>,
    detail_level: u32,
    camera_displacement: Option<[f32; 2]>,
) -> bool {
    let sim = scene.sim();
    let rules = &scene.runtime.resources.rules;
    let id = slot(scene, plant);
    let before = (sim.state_hash(), sim.rng_state());
    let before_runtime = serde_json::to_value(sim.anim(id).unwrap().runtime()).unwrap();
    let building = sim.entities().get(plant).unwrap();
    let frame = crate::app::presentation::frame::PresentationFrame::capture(
        &scene.runtime,
        &Default::default(),
        false,
    );
    let record = frame.object(plant).unwrap();
    let order = NativeDisplayOrder::from_world(&sim, None);
    let light = CellLightGrid::new();
    let cell = (building.position.rx(), building.position.ry());
    let coord = sim.anim_absolute_coord(id).unwrap();
    let center = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let displacement = camera_displacement.unwrap_or([0.0; 2]);
    let camera = [
        center.0 - 400.0 + displacement[0],
        center.1 - 300.0 + displacement[1],
    ];
    let viewport = [camera[0], camera[1], 800.0, 600.0];
    let local_owner = sim.session().current_house();
    let viewer = local_owner.map(|owner| sim.interner().resolve(owner));
    let mut observer = super::super::helpers::observer_draw_context(
        sim.client_world(),
        building,
        viewer,
        local_owner,
        Some(rules),
    );
    observer.drawn_voxel = Some(false);
    let material = DrawState::for_building_slot_anims(
        record,
        sim.session().binary_frame(),
        super::super::units::house_color_to_remap_row(HouseColorIndex(0)),
        observer,
    );
    assert!(material.visible);
    let mut house_colors = crate::map::houses::HouseColorMap::new();
    house_colors.insert(OWNER.to_owned(), HouseColorIndex(0));
    let hidden = Default::default();
    let mut prepared = PlannedObjects::default();

    emit_building_anims(
        &mut prepared,
        &order,
        atlas,
        rules.art(),
        Some(rules),
        "GAPOWR",
        HouseColorIndex(0),
        light.building_body_tint_at(cell),
        crate::app::presentation::lighting::body_palette_light(&light, cell, 0),
        &light,
        cell,
        sim,
        &frame,
        local_owner,
        record,
        &super::admitted_slot_anims(
            sim,
            &frame,
            record,
            crate::app::presentation::instances::TacticalAdmission {
                corner: camera,
                size: [800.0, 600.0],
            },
        ),
        &mut super::super::overlays::AnimTypeArts::new(rules, atlas),
        &|_| 0,
        crate::render::batch::DepthAxis::NONE.origin_y,
        crate::render::batch::DepthAxis::NONE.world_height,
        viewport,
        material.state,
        0,
        detail_level as i32,
    );
    let mut parents = PlannedObjects::default();
    build_display_effect_instances(
        &DisplayEffectInputs {
            unit_motion: None,
            sim,
            frame: &frame,
            rules,
            camera,
            render_size: [800, 600],
            tactical: [0, 0, 800, 600],
            zoom: 1.0,
            axis: crate::render::batch::DepthAxis::NONE,
            z_seed: crate::render::native_z::DEFAULT_Z,
            atlas: Some(atlas),
            detail,
            detail_level,
            lighting: &light,
            retained_anim_intensities: None,
            house_colors: &house_colors,
            hidden_super_anims: &hidden,
            show_hidden: false,
            local_owner,
            observe_particles: false,
        },
        &mut parents,
        &order,
        prepared,
    );
    let count = lower_object_instances(parents)
        .iter()
        .flat_map(|layer| &layer.owners)
        .filter(|&&owner| owner == id)
        .count();
    assert!(count <= 1, "one retained slot draws at most one body");
    assert_eq!((sim.state_hash(), sim.rng_state()), before);
    assert_eq!(slot(scene, plant), id);
    assert_eq!(
        serde_json::to_value(sim.anim(id).unwrap().runtime()).unwrap(),
        before_runtime
    );
    count == 1
}

fn check_performance(detail: &RefCell<DetailState>, native: &serde_json::Value, context: &str) {

    let actual = serde_json::to_value(detail.borrow().observation()).unwrap();
    for (rust, original) in [
        ("frame_rate", "current_fps"),
        ("logic_visits", "logic_count"),
        ("minimum", "minimum"),
        ("buffer", "buffer"),
        ("reduced", "reduced"),
        ("initialized", "timer_initialized"),
    ] {
        assert_eq!(actual[rust], native[original], "{context}: {rust}");
    }
    assert_eq!(
        actual["sample_start"], native["timer_words"][0],
        "{context}"
    );
    assert_eq!(
        actual["sample_duration"], native["timer_words"][2],
        "{context}"
    );
}

fn sampled_detail(fps: u32) -> RefCell<DetailState> {
    let mut detail = DetailState::new();
    for _ in 0..fps {
        detail.record_logic_visit();
    }
    detail.throttle_tail(0);
    assert_eq!(detail.frame_rate(), fps);
    RefCell::new(detail)
}
