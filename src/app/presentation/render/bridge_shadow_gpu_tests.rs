use super::draw_passes::draw_bridge_shadows;
use crate::render::batch::{BatchRenderer, InstanceBufferPool};
use crate::render::native_z::{DEFAULT_Z, stored_z};
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded, sprite};

use crate::app::presentation::instances::bridges::{
    build_bridge_body_instances_inner, build_bridge_shadow_instances_inner,
};
use crate::app::presentation::instances::{CellBodyDraw, submit_cell_body_sweep};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::render::batch::{CameraUniform, SpriteInstance};
use crate::render::bridge_atlas::{BridgeAtlas, BridgeFrameKind, build_bridge_atlas};
use crate::render::terrain_draw_gpu_tests::extent;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use serde_json::Value;
use std::collections::BTreeMap;

struct RetailBridgeFixture {
    assets: AssetManager,
    theater: crate::map::theater::TheaterData,
    rules: crate::rules::ruleset::RuleSet,
    registry: OverlayTypeRegistry,
    names: BTreeMap<u8, String>,
}

impl RetailBridgeFixture {
    fn load(packet: &Value) -> Self {
        let root =
            std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
        let mut assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let mode = IniFile::from_bytes(assets.get_ref("MPBattleMD.ini").unwrap()).unwrap();
        let map = packet["inputs"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|source| {
                let name = source["name"].as_str().unwrap();
                name.ends_with(".MAP").then(|| {
                    let bytes = assets.get_ref(name).expect("physical scenario layer");
                    assert_eq!(
                        crate::util::sha256::sha256_hex(bytes),
                        source["sha256"].as_str().unwrap(),
                        "scenario rules must use the native packet's physical map"
                    );
                    IniFile::from_bytes(bytes).unwrap()
                })
            });
        let (mut rules, _, art, _) = crate::app::loading::init_helpers::load_rules_with_merged_ini(
            &assets,
            Some(&mode),
            map.as_ref(),
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let registry = rules.overlay_registry().clone();
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        if packet["inputs"]["building"].is_object() {

            rules.bind_building_rubble_assets(&assets, theater.extension, "TEMPERATE");
        }
        for source in packet["inputs"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|source| {
                let name = source["name"].as_str().unwrap().to_ascii_lowercase();
                name.ends_with(".tem") || name.ends_with(".shp")
            })
        {
            assert_eq!(
                crate::util::sha256::sha256_hex(
                    assets.get_ref(source["name"].as_str().unwrap()).unwrap()
                ),
                source["sha256"].as_str().unwrap(),
                "GPU fixture and original caller must use the same physical SHP"
            );
        }
        let mut names: BTreeMap<_, _> = ["BRIDGE1", "BRIDGE2", "BRIDGEB1", "BRIDGEB2"]
            .into_iter()
            .map(|name| (registry.id_for_name(name).unwrap(), name.to_owned()))
            .collect();
        if let Some(index) = packet["inputs"]["rubble_overlay"]["index"].as_u64() {
            let id = registry.id_for_name("RUBBLE_OVERLAY").unwrap();
            assert_eq!(u64::from(id), index);
            names.insert(id, registry.name(id).unwrap().to_owned());
        }
        if packet["inputs"]["crate_overlay"].is_object() {
            let id = registry.id_for_name("CRATE").unwrap();
            names.insert(id, registry.name(id).unwrap().to_owned());
        }
        Self {
            assets,
            theater,
            rules,
            registry,
            names,
        }
    }

    fn atlas(&self, gpu: &Gpu, batch: &BatchRenderer) -> BridgeAtlas {
        let rubble_arts: Vec<_> = self.rules.building_rubble_arts().cloned().collect();
        build_bridge_atlas(
            &gpu.device,
            &gpu.queue,
            batch,
            &self.names,
            &self.assets,
            &self.theater.iso_palette,
            &self.theater.unit_palette,
            self.theater.extension,
            "TEMPERATE",
            &self.registry,
            self.rules.art(),
            &rubble_arts,
        )
        .unwrap()
    }

    fn instances(
        &self,
        input: &Value,
        atlas: &BridgeAtlas,
        size: [u32; 2],
        kind: BridgeFrameKind,
    ) -> (CameraUniform, Vec<SpriteInstance>, Vec<CellBodyDraw>) {
        let cells: Vec<&Value> = input.get("cells").map_or_else(
            || vec![input],
            |cells| cells.as_array().unwrap().iter().collect(),
        );
        let coords = |cell: &Value, axis: usize| cell["coords"][axis].as_u64().unwrap() as u16;
        let first = cells[0];
        let (rx, ry) = (coords(first, 0), coords(first, 1));
        let flags = self
            .registry
            .flags(
                self.registry
                    .id_for_name(first["type"].as_str().unwrap())
                    .unwrap(),
            )
            .unwrap();
        let is_rubble = flags.is_rubble && !flags.crate_type;
        let is_crate = flags.crate_type;
        let mut terrain = test_grid(
            cells.iter().map(|c| coords(c, 0)).max().unwrap() + 1,
            cells.iter().map(|c| coords(c, 1)).max().unwrap() + 1 + u16::from(is_rubble),
            test_flat_cell,
        );
        for cell_input in &cells {
            let cell = terrain
                .cell_mut_for_test(coords(cell_input, 0), coords(cell_input, 1))
                .unwrap();
            cell.level = cell_input["level"].as_i64().unwrap() as u8;
            cell.bridge_facts.raw_flags = cell_input["flags"].as_u64().unwrap() as u32;
        }
        let mut interner = crate::sim::intern::StringInterner::new();
        let mut overlay_entries = Vec::new();
        let mut live_grid = None;
        if is_rubble {
            let overlay_id = self
                .registry
                .id_for_name(first["type"].as_str().unwrap())
                .unwrap();

            for y in [ry, ry + 1] {
                terrain.cell_mut_for_test(rx, y).unwrap().level =
                    first["level"].as_i64().unwrap() as u8;
                overlay_entries.push(crate::map::overlay::OverlayEntry {
                    rx,
                    ry: y,
                    overlay_id,
                    frame: first["state"].as_u64().unwrap() as u8,
                });
            }
            let mut grid = crate::sim::overlay_grid::OverlayGrid::from_overlay_entries(
                &overlay_entries,
                terrain.width(),
                terrain.height(),
            );
            if first["clear_rubble_type"] != true {
                let type_id = interner.intern(input["building_type"].as_str().unwrap());
                grid.cell_mut_for_test(rx, ry).rubble_building_type = Some(type_id);
            }
            if first["overlay_id"].as_i64() == Some(-1) {

                assert_eq!(grid.clear_overlay(rx, ry), Some(overlay_id));
            }
            live_grid = Some(grid);
        } else if is_crate {
            for cell in &cells {
                overlay_entries.push(crate::map::overlay::OverlayEntry {
                    rx: coords(cell, 0),
                    ry: coords(cell, 1),
                    overlay_id: self
                        .registry
                        .id_for_name(cell["type"].as_str().unwrap())
                        .unwrap(),
                    frame: cell["state"].as_u64().unwrap() as u8,
                });
            }
            let mut grid = crate::sim::overlay_grid::OverlayGrid::from_overlay_entries(
                &overlay_entries,
                terrain.width(),
                terrain.height(),
            );
            for cell in &cells {
                if cell["overlay_id"].as_i64() == Some(-1) {
                    assert!(
                        grid.clear_overlay(coords(cell, 0), coords(cell, 1))
                            .is_some()
                    );
                }
            }
            live_grid = Some(grid);
        }

        let live_grid = live_grid.unwrap_or_else(|| {
            let mut grid =
                crate::sim::overlay_grid::OverlayGrid::new(terrain.width(), terrain.height());
            for cell_input in &cells {
                let live = grid.cell_mut_for_test(coords(cell_input, 0), coords(cell_input, 1));
                live.overlay_id = Some(
                    self.registry
                        .id_for_name(cell_input["type"].as_str().unwrap())
                        .unwrap(),
                );
                live.overlay_data = cell_input["state"].as_u64().unwrap() as u8;
            }
            grid
        });

        let point = crate::map::terrain::iso_to_screen(rx, ry, 0);
        let mut camera = camera(size);
        camera.camera_pos = [
            point.0 - first["cell_point"][0].as_i64().unwrap() as f32,
            point.1
                - first["cell_point"][1].as_i64().unwrap() as f32
                - input["viewport_y"].as_i64().unwrap() as f32,
        ];

        let (mut instances, mut draws) = (Vec::new(), Vec::new());
        match kind {
            BridgeFrameKind::Shadow => build_bridge_shadow_instances_inner(
                crate::render::cell_window::CellWindow::Whole,
                &terrain,
                atlas,
                &self.names,
                &overlay_entries,
                Some(&live_grid),
                (is_rubble || is_crate).then_some(&self.registry),
                is_rubble.then_some((&self.rules, &interner)),
                camera.world_origin_y,
                camera.world_height,
                camera.camera_pos[0],
                camera.camera_pos[1],
                size[0] as f32,
                size[1] as f32,
                &mut instances,
            ),
            BridgeFrameKind::Body => {
                let mut bodies = Vec::new();
                build_bridge_body_instances_inner(
                    &terrain,
                    Some(&live_grid),
                    atlas,
                    &self.names,
                    &crate::map::lighting::CellLightGrid::new(),
                    camera.world_origin_y,
                    camera.world_height,
                    camera.camera_pos[0],
                    camera.camera_pos[1],
                    size[0] as f32,
                    size[1] as f32,
                    &mut bodies,
                );

                submit_cell_body_sweep(bodies, &mut instances, &mut draws);
            }
        }
        let admitted = input["expect_no_draw"] != true
            && input["expect_clipped"] != true
            && input["overlay_id"].as_i64() != Some(-1);
        assert_eq!(
            instances.len(),
            if admitted { cells.len() } else { 0 },
            "original caller admits {}",
            input["name"]
        );
        let repeat = input["repeat"].as_u64().unwrap() as usize;
        (camera, instances.repeat(repeat), draws.repeat(repeat))
    }
}

fn assert_native_cell_sweep_order(
    fixture: &RetailBridgeFixture,
    atlas: &BridgeAtlas,
    packet: &Value,
) {
    let calls: Vec<_> = packet["traversal"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["piece"] == "shadow")
        .collect();
    let mut terrain = test_grid(32, 32, test_flat_cell);
    let mut live_grid = crate::sim::overlay_grid::OverlayGrid::new(32, 32);
    let id = fixture.registry.id_for_name("BRIDGE1").unwrap();
    let mut identity_by_position = BTreeMap::new();
    let mut expected = Vec::new();
    for call in calls {
        let coords: [u16; 2] = std::array::from_fn(|i| call["coords"][i].as_u64().unwrap() as u16);
        expected.push(coords);
        let cell = terrain.cell_mut_for_test(coords[0], coords[1]).unwrap();
        cell.bridge_facts.raw_flags = 0x180;
        live_grid.cell_mut_for_test(coords[0], coords[1]).overlay_id = Some(id);
        let point = crate::map::terrain::iso_to_screen(coords[0], coords[1], 0);

        assert_eq!(point.0, call["point"][0].as_i64().unwrap() as f32);
        assert_eq!(point.1 - 15.0, call["point"][1].as_i64().unwrap() as f32);
        let input = serde_json::json!({"name":"traversal identity", "coords":coords,
            "level":0,"flags":384,"state":0,"type":"BRIDGE1", "repeat":1,
            "cell_point":[(point.0+600.0) as i32,(point.1-200.0) as i32], "viewport_y":0});

        let (_, one, _) = fixture.instances(&input, atlas, [1024, 1024], BridgeFrameKind::Shadow);
        assert!(
            identity_by_position
                .insert(one[0].position.map(f32::to_bits), coords)
                .is_none()
        );
    }
    let mut instances = Vec::new();
    build_bridge_shadow_instances_inner(
        crate::render::cell_window::CellWindow::Whole,
        &terrain,
        atlas,
        &fixture.names,
        &[],
        Some(&live_grid),
        None,
        None,
        -100.0,
        1000.0,
        -600.0,
        200.0,
        1024.0,
        1024.0,
        &mut instances,
    );
    let actual: Vec<_> = instances
        .iter()
        .map(|instance| {
            *identity_by_position
                .get(&instance.position.map(f32::to_bits))
                .unwrap()
        })
        .collect();
    assert_eq!(
        actual, expected,
        "bridge instance order must preserve native cell sweep"
    );
}

fn assert_native_shadow_rows(
    fixture: &RetailBridgeFixture,
    gpu: &Gpu,
    batch: &BatchRenderer,
    atlas: &BridgeAtlas,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    rows: &[&Value],
    building_type: Option<&str>,
) {
    let mut renderer = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, batch);
    let color = gpu.target(size, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut pool = InstanceBufferPool::new();
    for row in rows {
        let mut input = row["input"].clone();
        if let Some(building_type) = building_type {
            input["building_type"] = Value::from(building_type);
        }
        let (camera, instances, _) =
            fixture.instances(&input, atlas, size, BridgeFrameKind::Shadow);
        if row["name"] == "repeat" {
            assert_eq!(instances.len(), 2);
            assert_eq!(row["steps"].as_array().unwrap().len(), 2);
        }
        batch.write_camera(&gpu.queue, camera);
        renderer.prepare(&gpu.device, &color, &dv, camera);
        pool.upload_on_device(
            &gpu.device,
            &gpu.queue,
            "cell-shadow-native-row",
            &instances,
        );
        let background = input["background"].as_u64().unwrap() as u16;
        let old_z = input["old_z"].as_u64().unwrap() as u16;
        let initial = encoded(background, format).repeat((size[0] * size[1]) as usize);
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &initial,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: Some(size[1]),
            },
            extent(size),
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(&mut encoder, &cv, &dv, old_z, wgpu::LoadOp::Load);
        let clip = std::array::from_fn(|i| input["clip"][i].as_u64().unwrap() as u32);
        draw_bridge_shadows(
            &mut encoder,
            &cv,
            &dv,
            &mut renderer,
            clip,
            batch,
            pool.get("cell-shadow-native-row"),
            &instances,
            Some(&atlas.texture),
        );
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let output = gpu.finish(encoder, &reads, size);
        crate::render::terrain_draw_gpu_tests::assert_native_color_and_depth(
            &output, row, format, size,
        );
    }
}
