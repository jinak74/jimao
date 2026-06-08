use super::*;
use crate::headless_scenario::HeadlessScenario;
use crate::render::batch::InstanceBufferPool;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::world::{FrameEffects, TickLane};
use serde_json::Value;

const ORE: (u16, u16) = (123, 33);

fn ordinary_frame(scene: &mut HeadlessScenario, payload: Option<Command>) {
    let owner = scene.sim().session().current_house().unwrap();
    let commands: Vec<_> = payload
        .into_iter()
        .map(|payload| CommandEnvelope::new(owner, scene.sim().session().tick(), payload))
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

fn one_owned(scene: &HeadlessScenario, name: &str) -> u64 {
    let owner = scene.sim().session().current_house().unwrap();
    let ids: Vec<_> = scene
        .sim()
        .entities()
        .iter_sorted()
        .filter_map(|(id, entity)| {
            (entity.owner() == owner
                && scene.sim().interner().resolve(entity.type_ref()) == name
                && !entity.lifecycle.in_limbo())
            .then_some(id)
        })
        .collect();
    assert_eq!(ids.len(), 1, "one normal live {name}");
    ids[0]
}

fn paid_soviet_opening(root: &std::path::Path) -> HeadlessScenario {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};
    let mut launch = crate::headless_scenario::battle_session(
        "GoldSt.mmx",
        &[(LaunchCountry::France, AiDifficulty::Easy)],
    );
    launch.local_slot_mut().country = LaunchCountry::Russia;
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(3);
    launch.options.starting_credits = 50_000;
    launch.options.unit_count = 0;
    launch.options.tech_level = 10;
    launch.options.shroud = false;
    launch.options.fog_of_war = false;
    let mut scene =
        crate::headless_scenario::load_session(root, "GoldSt.mmx", 305419896, launch).unwrap();
    let mcv = one_owned(&scene, "SMCV");
    for frame in 0..4200 {
        let payload = match frame {
            0 => Some(Command::Move {
                entity_id: mcv,
                target_rx: 108,
                target_ry: 30,
            }),
            300 => Some(Command::DeployMcv { entity_id: mcv }),
            400 | 1200 | 3000 => {
                let name = match frame {
                    400 => "NAPOWR",
                    1200 => "NAREFN",
                    _ => "NARADR",
                };
                Some(Command::QueueProduction {
                    type_id: scene.sim().interner().get(name).unwrap(),
                })
            }
            1100 | 2800 | 4000 => {
                let (name, rx, ry) = match frame {
                    1100 => ("NAPOWR", 110, 33),
                    2800 => ("NAREFN", 112, 35),
                    _ => ("NARADR", 110, 37),
                };
                let owner = scene.sim().session().current_house().unwrap();
                let type_id = scene.sim().interner().get(name).unwrap();
                assert!(
                    crate::sim::production::ready_building_entity_for_owner(
                        scene.sim(),
                        &scene.runtime.resources.rules,
                        owner,
                        type_id,
                    )
                    .is_some(),
                    "normal paid {name} ready before the fixture click"
                );
                Some(Command::PlaceReadyBuilding { type_id, rx, ry })
            }
            2900 => Some(Command::Stop {
                entity_id: one_owned(&scene, "HARV"),
            }),
            _ => None,
        };
        ordinary_frame(&mut scene, payload);
    }
    for name in ["NACNST", "NAPOWR", "NAREFN", "NARADR", "HARV"] {
        one_owned(&scene, name);
    }
    let owner = scene.sim().session().current_house().unwrap();
    assert!(crate::sim::radar::has_radar_for_owner(
        scene.sim(),
        &scene.runtime.resources.rules,
        scene.sim().interner().resolve(owner),
    ));
    scene
}

struct Presented {
    format: wgpu::TextureFormat,
    batch: BatchRenderer,
    minimap: MinimapRenderer,
}

fn new_presentation(gpu: &Gpu, scene: &HeadlessScenario, format: wgpu::TextureFormat) -> Presented {
    let overlay_colors = HashMap::new();
    let overlay_data = crate::app::loading::transitions::build_minimap_overlay_data(
        &scene.map.overlays,
        &scene.map.terrain_objects,
        Some(scene.runtime.resources.rules.overlay_registry()),
        Some(&scene.runtime.resources.rules),
    );
    let view = scene.runtime.view();
    let grid = crate::map::terrain::build_terrain_grid_from_resolved(
        view.resolved_terrain().unwrap(),
        None,
    );
    let (bounds, revision) = view.playfield_authority();
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera([MINIMAP_WIDTH, MINIMAP_HEIGHT]));
    let minimap = MinimapRenderer::new(
        &gpu.device,
        &gpu.queue,
        &batch,
        &grid,
        Some(&scene.runtime),
        &overlay_data,
        &overlay_colors,
        &scene.map.header.theater,
        bounds,
        revision,
    );
    Presented {
        format,
        batch,
        minimap,
    }
}

fn read_uploaded(gpu: &Gpu, presented: &mut Presented) -> Vec<u8> {
    let size = [MINIMAP_WIDTH, MINIMAP_HEIGHT];
    let instance = SpriteInstance {
        position: [0.0, 0.0],
        size: size.map(|v| v as f32),
        uv_size: [1.0; 2],
        alpha: 1.0,
        tint: [1.0; 3],
        ..Default::default()
    };
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "minimap-upload", &[instance]);
    let (buffer, count) = pool.get("minimap-upload").unwrap();
    let color = gpu.target(size, presented.format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    presented
        .minimap
        .encode_composition(&gpu.device, &mut encoder);
    clear(
        &mut encoder,
        &cv,
        &dv,
        u16::MAX,
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
    );
    {
        let mut pass =
            crate::app::presentation::sidebar_render::begin_main_load_pass(&mut encoder, &cv, &dv);
        presented.batch.draw_with_buffer_ui_passthrough(
            &mut pass,
            presented.minimap.map_texture(),
            buffer,
            count,
        );
    }
    let read = gpu.read(&mut encoder, &color);
    gpu.finish(encoder, &[read], size).remove(0)
}

fn revealed_picture(presented: &Presented) -> Vec<u8> {
    let minimap = &presented.minimap;
    let terrain = minimap.native_radar_terrain.as_ref().unwrap();
    let geometry = terrain.geometry();
    let width = geometry.generated_size().0 as u32;
    let mut rgba = COLOR_SHROUD.repeat((MINIMAP_WIDTH * MINIMAP_HEIGHT) as usize);
    for (index, &word) in terrain.generated_rgb565().iter().enumerate() {
        let pixel = (index as u32 % width, index as u32 / width);
        let [red, green, blue] = crate::render::native_surface_format::RGB565.unpack_rgb8(word);
        if let Some((x, y)) = aperture_pixel(Some(geometry), pixel) {
            set_pixel(&mut rgba, MINIMAP_WIDTH, x, y, [red, green, blue, 255]);
        }
    }
    for store in &minimap.stores {
        let (x, y) = store.pixel();
        set_pixel(&mut rgba, MINIMAP_WIDTH, x, y, store.color());
    }
    if presented.format == wgpu::TextureFormat::Bgra8UnormSrgb {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    rgba
}

fn present(
    gpu: &Gpu,
    scene: &mut HeadlessScenario,
    presentations: &mut [Presented],
) -> crate::app::presentation::render::minimap_transaction::MinimapPresentationCommit {
    let before = scene.sim().state_hash();

    let cells = scene.runtime.take_radar_terrain_dirty();
    for presented in presentations.iter_mut() {
        presented
            .minimap
            .queue_radar_terrain_cells(cells.iter().copied());
    }
    let runtime = &scene.runtime;
    let view = runtime.view();
    let frame = crate::app::presentation::frame::PresentationFrame::capture(
        runtime,
        &Default::default(),
        false,
    );
    let colors = HouseColorMap::new();
    let overlay_colors = HashMap::new();
    let mut first = None;
    for presented in presentations.iter_mut() {
        let commit = crate::app::presentation::render::minimap_transaction::present_minimap_frame(
            &mut presented.minimap,
            |minimap| {
                Ok::<_, std::convert::Infallible>(minimap.update_unit_dots(
                    &gpu.device,
                    &gpu.queue,
                    &frame,
                    view.logic_order(),
                    view.houses(),
                    &colors,
                    view.session().tick(),
                    view.session().binary_frame(),
                    view.session().current_house(),
                    view.fog(),
                    view.house_alliances(),
                    true,
                    view.control_projection(),
                    Some(&runtime.resources.rules),
                    Some(view.interner()),
                    view.overlay_grid(),
                    &overlay_colors,
                    view.resolved_terrain(),
                    None,
                    0,
                ))
            },
        )
        .unwrap();
        match first {
            None => first = Some(commit),
            Some(first) => assert_eq!(commit, first, "both target formats consume the same batch"),
        }
    }
    assert_eq!(
        scene.sim().state_hash(),
        before,
        "presentation/ack preserves simulation/RNG"
    );
    first.expect("at least one presentation")
}

fn backlogs_empty(presentations: &mut [Presented]) -> bool {
    presentations.iter_mut().all(|presented| {
        AsMut::<crate::render::radar::RadarTerrainBacklog>::as_mut(&mut presented.minimap)
            .cells()
            .is_empty()
    })
}
