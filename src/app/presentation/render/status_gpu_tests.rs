use super::draw_plan_lowering::{
    NativeDisplayOrder, OwnedPlannedObject, lower_ground_object_instances,
};
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::ui_overlays::{StatusViewport, techno_extras_for_parent};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::entities::EntityCategory;
use crate::render::batch::{BatchRenderer, InstanceBufferPool};
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::tactical_draw_plan::SpriteEncoding;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::sim::{
    combat::Health, components::DriveCoord, game_entity::GameEntity, world::Simulation,
};
use crate::ui::main_menu_dialogs::options::HealthBarMode;
use serde_json::Value;

#[test]
#[ignore = "requires retail assets and GPU; sharp health bars grown by whole steps across wheel zoom"]
fn wheel_zoom_grows_mobile_health_by_whole_steps() {
    wheel_zoom_health_pixels("MTNK", EntityCategory::Unit);
}

#[test]
#[ignore = "requires retail assets and GPU; issue3097 infantry health across wheel zoom"]
fn wheel_zoom_grows_infantry_health_by_whole_steps() {
    wheel_zoom_health_pixels("E1", EntityCategory::Infantry);
}

fn wheel_zoom_health_pixels(type_name: &str, category: EntityCategory) {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle rules");
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let size = [256, 256];
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let overlay = SelectionOverlay::new_on_device(
        &gpu.device,
        &gpu.queue,
        &batch,
        Some(&assets),
        crate::render::interface_picture::PictureSizes::None,
    );
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let object = retail.rules.object(type_name).unwrap();
    let type_ref = sim.intern(type_name);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        1,
        20,
        20,
        0,
        0,
        owner,

        Health::new(if category == EntityCategory::Infantry {
            object.strength / 2
        } else {
            object.strength
        }),
        type_ref,
        category,
        0,
        5,
        false,
    );
    entity.lifecycle.set_in_limbo_for_test(false);
    entity
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
    entity.seldom.selection.set_selected_for_test(true);
    sim.entities_mut_for_test().insert(entity);
    sim.resubmit_entity_display_for_test(1);
    let entity = sim.entities().get(1).unwrap();
    let coord = crate::sim::movement::ground_pose::object_get_coords(entity, None);
    let point = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let mut cam = camera(size);
    cam.camera_pos = [point.0 - 63.0, point.1 - 100.0];
    let anchor = point;
    let pip_count = if category == EntityCategory::Infantry {
        8
    } else {
        17
    };

    let middle_x = if category == EntityCategory::Infantry {
        2
    } else {
        1
    };
    let mut reference: Option<(Vec<u8>, [u32; 2], [i32; 2])> = None;
    let mut native_infantry_fills = None;

    for (zoom, step) in [(1.0, 1), (1.25, 1), (0.8, 1), (1.0 / 1.5, 1), (2.0, 2)] {
        cam.zoom = zoom;
        batch.write_camera(&gpu.queue, cam);

        let world = size.map(|v| (v as f32 / zoom).ceil() as u32);
        let status = techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, &retail.rules, 1),
            Some(&retail.rules),
            &overlay,
            None,
            Some("Americans"),
            StatusViewport {
                camera: cam.camera_pos,
                size: size.map(|n| n as f32 / zoom),
                zoom,
                ignore_visibility: true,
            },
            HealthBarMode::Vanilla,
        );
        assert!(status.background.is_some());
        let visible_pips = if category == EntityCategory::Infantry {

            *native_infantry_fills.get_or_insert_with(|| {
                assert_eq!(zoom, 1.0);
                assert!(status.fills.len() > 0 && status.fills.len() < pip_count);
                status.fills.len()
            })
        } else {
            pip_count
        };
        assert_eq!(status.fills.len(), visible_pips);
        let display = NativeDisplayOrder::new(&[1]);
        let draw = display.object_draw(1, SpriteEncoding::Plain).unwrap();
        let mut parent = OwnedPlannedObject::object(draw, vec![]);
        parent.status = Some(status);
        let mut layer = lower_ground_object_instances(vec![parent]);
        super::object_extras::defer_health_to_frame(&mut layer, cam.camera_pos, zoom);
        let mut pool = InstanceBufferPool::new();
        pool.upload_on_device(
            &gpu.device,
            &gpu.queue,
            "object_extras",
            &layer.extras_instances,
        );
        let a = ShroudBuffer::fixture(
            &gpu.device,
            &gpu.queue,
            world,
            cam.camera_pos,

            &(0..world[0] * world[1])
                .map(|index| {
                    if index % world[0] < 63 + middle_x {
                        0
                    } else {
                        127
                    }
                })
                .collect::<Vec<_>>(),
        );
        batch.bind_shroud(&gpu.device, Some(&a));
        let color = gpu.target(size, format);
        let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
        let cv = color.create_view(&Default::default());
        let dv = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            u16::MAX,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        super::object_extras::draw_object_extras(
            &mut encoder,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, size[0], size[1]],
            &batch,
            Some(&overlay),
            pool.get("object_extras").map(|(buffer, _)| buffer),
            None,
            &layer,
        );
        if zoom != 1.0 {
            let cameras = batch.create_frame_world_cameras(&gpu.device, zoom, Some(&a));
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                &mut encoder,
                &cv,
                &dv,
            );
            super::object_extras::draw_frame_health(
                &mut pass,
                &batch,
                Some(&overlay),
                pool.get("object_extras").map(|(buffer, _)| buffer),
                &layer,
                [&cameras[0], &cameras[1]],
            );
        }
        let read = gpu.read(&mut encoder, &color);
        let pixels = gpu.finish(encoder, &[read], size).remove(0);
        let mut bounds = [size[0], size[1], 0, 0];
        for (index, pixel) in pixels.chunks_exact(4).enumerate() {
            if pixel[..3] != [0; 3] {
                let x = index as u32 % size[0];
                let y = index as u32 / size[0];
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x + 1),
                    bounds[3].max(y + 1),
                ];
            }
        }
        assert!(
            bounds[0] < bounds[2] && bounds[1] < bounds[3],
            "visible health pixels"
        );
        let extent = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        let frame_anchor = [
            ((anchor.0 - cam.camera_pos[0]) * zoom + 0.5).floor() as i32,
            ((anchor.1 - cam.camera_pos[1]) * zoom + 0.5).floor() as i32,
        ];
        let mut strip = Vec::new();
        for y in bounds[1]..bounds[3] {
            let offset = ((y * size[0] + bounds[0]) * 4) as usize;
            strip.extend_from_slice(&pixels[offset..offset + extent[0] as usize * 4]);
        }

        let middle = [
            (bounds[0] + bounds[2]) as i32 - 2 * frame_anchor[0],
            (bounds[1] + bounds[3]) as i32 - 2 * frame_anchor[1],
        ];
        if let Some((reference, reference_extent, reference_middle)) = &reference {
            assert_eq!(
                extent,
                reference_extent.map(|v| v * step as u32),
                "zoom {zoom}: health footprint grown {step} times"
            );

            let grown: Vec<u8> = reference
                .chunks_exact(reference_extent[0] as usize * 4)
                .flat_map(|row| {
                    let row: Vec<u8> = row
                        .chunks_exact(4)
                        .flat_map(|pixel| pixel.repeat(step))
                        .collect();
                    std::iter::repeat_n(row, step).flatten()
                })
                .collect();
            assert!(
                strip == grown,
                "zoom {zoom}: health border, pip texels and spacing; first differing byte {:?}",
                strip
                    .iter()
                    .zip(&grown)
                    .position(|(actual, expected)| actual != expected)
            );

            assert!(
                (0..2).all(|axis| {
                    let expected = reference_middle[axis] as f32 * zoom;
                    (middle[axis] as f32 - expected).abs() <= 2.0
                }),
                "zoom {zoom}: health middle (x2) {middle:?} follows the zoomed world, \
                 100%'s (x2) {reference_middle:?}"
            );
        } else {
            reference = Some((strip, extent, middle));
        }
    }
}

#[cfg(feature = "phobos")]
#[test]
#[ignore = "requires retail assets and GPU; shield PIPBRD texture and E00 material"]
fn a_selected_mobile_shield_background_keeps_its_pipbrd_binding() {
    use crate::app::presentation::ui_overlays::TechnoExtras;
    use crate::rules::ini_parser::IniFile;
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &IniFile::from_str(
            "[MTNK]\nShieldType=S\n[ShieldTypes]\n0=S\n\
             [S]\nStrength=100\nInitialStrength=0\nRespawn=1\n",
        ),
    )
    .expect("physical Battle rules with an empty respawning shield");
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let size = [128, 96];
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let overlay = SelectionOverlay::new_on_device(
        &gpu.device,
        &gpu.queue,
        &batch,
        Some(&assets),
        crate::render::interface_picture::PictureSizes::None,
    );
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let id = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            20,
            20,
            0,
            0,
            &retail.rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let entity = sim.entity_mut_for_test(id).unwrap();
    entity.lifecycle.set_in_limbo_for_test(false);
    entity
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
    entity.seldom.selection.set_selected_for_test(true);

    sim.resubmit_entity_display_for_test(id);
    assert!(sim.display_layers().layer_of(id).is_some());
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    let entity = sim.entities().get(id).unwrap();
    let coord = crate::sim::movement::ground_pose::object_get_coords(entity, None);
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let mut cam = camera(size);
    cam.camera_pos = [x - 64.0, y - 60.0];
    let record =
        crate::app::presentation::frame::ObjectRecord::of_test_sim(&sim, &retail.rules, id);
    let strip = techno_extras_for_parent(
        &sim,
        &record,
        Some(&retail.rules),
        &overlay,
        None,
        Some("Americans"),
        StatusViewport {
            camera: cam.camera_pos,
            size: size.map(|n| n as f32),
            zoom: 1.0,
            ignore_visibility: true,
        },
        HealthBarMode::Vanilla,
    );
    assert_eq!(strip.fills.len(), 17, "the empty shield adds no PIPS fills");
    let background = strip.shield_background.expect("selected shield border");
    let a = ShroudBuffer::fixture(
        &gpu.device,
        &gpu.queue,
        size,
        cam.camera_pos,
        &vec![127; (size[0] * size[1]) as usize],
    );
    batch.bind_shroud(&gpu.device, Some(&a));
    batch.write_camera(&gpu.queue, cam);
    let display = NativeDisplayOrder::new(&[id]);
    let mut pool = InstanceBufferPool::new();
    let mut outputs = Vec::new();
    for status in [
        TechnoExtras {
            shield_background: Some(background),
            ..Default::default()
        },
        TechnoExtras {
            background: Some(background),
            ..Default::default()
        },
    ] {
        let mut parent = OwnedPlannedObject::object(
            display.object_draw(id, SpriteEncoding::Plain).unwrap(),
            vec![],
        );
        parent.status = Some(status);
        let layer = lower_ground_object_instances(vec![parent]);
        pool.upload_on_device(
            &gpu.device,
            &gpu.queue,
            "object_extras",
            &layer.extras_instances,
        );
        let color = gpu.target(size, format);
        let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
        let cv = color.create_view(&Default::default());
        let dv = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            u16::MAX,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        terrain.prepare(&gpu.device, &color, &dv, cam);
        super::object_extras::draw_object_extras(
            &mut encoder,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, size[0], size[1]],
            &batch,
            Some(&overlay),
            pool.get("object_extras").map(|(buffer, _)| buffer),
            None,
            &layer,
        );
        let read = gpu.read(&mut encoder, &color);
        outputs.push(gpu.finish(encoder, &[read], size).remove(0));
    }
    assert!(outputs[1].chunks_exact(4).any(|pixel| pixel[..3] != [0; 3]));
    assert_eq!(
        outputs[0], outputs[1],
        "the shield border uses the PIPBRD/E00 draw"
    );
}

#[test]
#[ignore = "requires retail assets and GPU; bracket delta leaves the scale pips in place"]
fn bracket_delta_moves_the_health_bar_but_not_the_scale_pips() {
    use crate::rules::ini_parser::IniFile;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let overlay = SelectionOverlay::new_on_device(
        &gpu.device,
        &gpu.queue,
        &batch,
        Some(&assets),
        crate::render::interface_picture::PictureSizes::None,
    );
    let strip = |delta: i32| {
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &IniFile::from_str(&format!(
                "[MTNK]\nPipScale=Ammo\nAmmo=3\nPixelSelectionBracketDelta={delta}\n"
            )),
        )
        .expect("physical Battle rules");
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        let id = sim
            .construct_object_limbo_at_height(
                "MTNK",
                "Americans",
                20,
                20,
                0,
                0,
                &retail.rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let entity = sim.entity_mut_for_test(id).unwrap();
        entity.lifecycle.set_in_limbo_for_test(false);
        entity
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        entity.seldom.selection.set_selected_for_test(true);
        entity.install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(3)));
        sim.resubmit_entity_display_for_test(id);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
        sim.fog_mut_for_test().reveal_all_for_owner(owner);
        let entity = sim.entities().get(id).unwrap();
        let coord = crate::sim::movement::ground_pose::object_get_coords(entity, None);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let extras = techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, &retail.rules, id),
            Some(&retail.rules),
            &overlay,
            None,
            Some("Americans"),
            StatusViewport {
                camera: [x - 64.0, y - 60.0],
                size: [128.0, 96.0],
                zoom: 1.0,
                ignore_visibility: true,
            },
            HealthBarMode::Vanilla,
        );
        let y = |list: &[crate::render::batch::SpriteInstance]| {
            list.iter().map(|pip| pip.position).collect::<Vec<_>>()
        };
        (y(&extras.fills), y(&extras.scale))
    };
    let (flat_fills, flat_scale) = strip(0);
    let (raised_fills, raised_scale) = strip(-12);
    assert_eq!(flat_scale.len(), 3, "three Ammo pips");
    assert_eq!(raised_scale, flat_scale, "the scale row ignores the delta");
    assert_eq!(raised_fills[0][1], flat_fills[0][1] - 12.0, "the bar moves");
}

#[test]
#[ignore = "requires retail assets and GPU; Mirage and Spy hover health through the production strip"]
fn a_hovered_enemy_mirage_worn_as_terrain_draws_no_health_strip() {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle rules");
    let rules = &retail.rules;
    let assets = AssetManager::new(
        &std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap()),
        MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let overlay = SelectionOverlay::new_on_device(
        &gpu.device,
        &gpu.queue,
        &batch,
        Some(&assets),
        crate::render::interface_picture::PictureSizes::None,
    );
    let center = crate::util::lepton::absolute_leptons_to_screen(20 * 256 + 128, 20 * 256 + 128, 0);
    let health_fills = |name: &str, selected: bool| {
        let mut sim = Simulation::new();
        let player = sim.intern("Player");
        let owner = sim.intern("Enemy");

        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let object = rules.object(name).unwrap();
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            1,
            20,
            20,
            0,
            0,
            owner,
            Health::new(object.strength),
            sim.intern(name),
            EntityCategory::from(object.category),
            0,
            5,
            false,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.seldom.selection.set_selected_for_test(selected);
        let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
        disguise.acquire(0, None, None);
        entity.seldom.disguise = Some(disguise);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
        sim.fog_mut_for_test().reveal_all_for_owner(player);
        sim.entities_mut_for_test().insert(entity);
        sim.resubmit_entity_display_for_test(1);
        techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, rules, 1),
            Some(rules),
            &overlay,
            Some(1),
            Some("Player"),
            StatusViewport {
                camera: [center.0 - 400.0, center.1 - 300.0],
                size: [800.0, 600.0],
                zoom: 1.0,
                ignore_visibility: false,
            },
            HealthBarMode::Vanilla,
        )
        .fills
        .len()
    };
    assert_eq!(health_fills("MGTK", false), 0);
    assert!(health_fills("MGTK", true) > 0);
    assert!(health_fills("SPY", false) > 0);
}

fn primary_label_rules_with_fixed_art_override(
    assets: &AssetManager,
    root: &std::path::Path,
) -> crate::rules::ruleset::RuleSet {
    use crate::rules::{ini_parser::IniFile, retail_sources::RetailRulesSources};
    let mut sources = RetailRulesSources::select(assets).unwrap();
    sources
        .artmd
        .ini
        .merge(&IniFile::from_str("[GAWEAP]\nFoundation=1x1\n"));
    let audio = crate::rules::audio_sources::AudioDefinitions::select(assets);
    let mut owner = sources
        .into_owner(
            std::sync::Arc::clone(audio.sounds()),
            std::sync::Arc::clone(audio.eva()),
        )
        .unwrap();
    let mut scenario_assets = assets.clone();
    scenario_assets.register_neutral_archives().unwrap();
    crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
        root,
        &mut scenario_assets,
        None,
    )
    .unwrap();
    let map = crate::map::source::load_map_by_name_or_path_with_assets(
        root,
        "XMP03T4.MAP",
        &scenario_assets,
    )
    .unwrap();
    let mode =
        crate::rules::retail_sources::select_ini(&scenario_assets, "MPBattleMD.ini").unwrap();
    let (mut rules, _, art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&mode.ini)),
            &map.map.ini,
        )
        .unwrap()
        .into_parts();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn overlay_resource<'a>(
    overlay: &'a SelectionOverlay,
    pool: &'a InstanceBufferPool,
) -> Option<(&'a SelectionOverlay, &'a wgpu::Buffer)> {
    pool.get("object_extras")
        .map(|(buffer, _)| (overlay, buffer))
}

fn write_color(gpu: &Gpu, color: &wgpu::Texture, size: [u32; 2], bytes: &[u8]) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: Some(size[1]),
        },
        color.size(),
    );
}

fn install_pixels(bytes: &mut [u8], pixels: &Value, size: [u32; 2], format: wgpu::TextureFormat) {
    for pixel in pixels.as_array().unwrap() {
        let offset = (pixel[1].as_u64().unwrap() as usize * size[0] as usize
            + pixel[0].as_u64().unwrap() as usize)
            * 4;
        bytes[offset..offset + 4]
            .copy_from_slice(&encoded(pixel[2].as_u64().unwrap() as u16, format));
    }
}

fn install_z(z: &mut [u16], pixels: &Value, size: [u32; 2]) {
    for pixel in pixels.as_array().unwrap() {
        z[pixel[1].as_u64().unwrap() as usize * size[0] as usize
            + pixel[0].as_u64().unwrap() as usize] = pixel[2].as_u64().unwrap() as u16;
    }
}

fn assert_pixels(
    actual: &[u8],
    initial: &[u8],
    pixels: &Value,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    sampled: bool,
    row: &Value,
) {
    let mut expected = initial.to_vec();
    install_pixels(&mut expected, pixels, size, format);
    if sampled {
        for pixel in pixels.as_array().unwrap() {
            let (x, y) = (
                pixel[0].as_u64().unwrap() as usize,
                pixel[1].as_u64().unwrap() as usize,
            );
            let offset = (y * size[0] as usize + x) * 4;
            assert_eq!(
                &actual[offset..offset + 4],
                &expected[offset..offset + 4],
                "{} {format:?} sample({x},{y})",
                row["name"]
            );
        }
    } else {
        for (index, pixel) in actual.chunks_exact(4).enumerate() {
            assert_eq!(
                pixel,
                &expected[index * 4..index * 4 + 4],
                "{} {format:?} color({},{})",
                row["name"],
                index % size[0] as usize,
                index / size[0] as usize
            );
        }
    }
}

fn assert_z(actual: &[u8], expected: &[u16], row: &Value) {
    for (index, pixel) in actual.chunks_exact(4).enumerate() {
        assert_eq!(
            crate::render::native_z::stored_z(f32::from_le_bytes(pixel.try_into().unwrap())),
            expected[index],
            "{} Z{index}",
            row["name"]
        );
    }
}

fn pair(value: &Value) -> [u32; 2] {
    std::array::from_fn(|i| value[i].as_u64().unwrap() as u32)
}
