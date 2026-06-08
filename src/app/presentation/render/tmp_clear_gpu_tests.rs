use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::lighting::{LightingProfileUnits, build_cell_light_grid_from_heights_and_units};
use crate::map::map_file::{MapCell, MapFile};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::terrain::{TilePlacement, build_terrain_grid_from_resolved, iso_to_screen};
use crate::map::theater::{TheaterData, TileImage, TileKey, load_theater, load_tile_images};
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::render::batch::{BatchRenderer, CameraUniform, InstanceBufferPool};
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::terrain_draw_gpu_tests::{
    Gpu, assert_native_color_and_depth, camera, clear, encoded, extent,
};
use crate::render::tile_atlas::TileAtlas;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

fn profile(input: &Value) -> LightingProfileUnits {
    let p = &input["scene_lighting"];
    LightingProfileUnits {
        ambient_percent: p["ambient_percent"].as_i64().unwrap() as i32,
        red_percent: p["red_percent"].as_i64().unwrap() as i32,
        green_percent: p["green_percent"].as_i64().unwrap() as i32,
        blue_percent: p["blue_percent"].as_i64().unwrap() as i32,
        ground_units: p["ground_units"].as_i64().unwrap() as i32,
        level_units: p["level_units"].as_i64().unwrap() as i32,
    }
}

fn a_pixels(input: &Value, size: [u32; 2]) -> Vec<u8> {
    if let Some(hex) = input["a_hex"].as_str() {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    } else {
        vec![input["a"].as_u64().unwrap() as u8; (size[0] * size[1]) as usize]
    }
}

fn assert_paid_deso_light_lifecycle(packet_path: &'static str, profile_path: &'static str) {
    use crate::app::presentation::lighting::MatchLighting;
    use crate::headless_scenario::radiation_test_evidence::visit_paid_deso_light_lifecycle;

    let packet = crate::test_fixture::json(packet_path);
    let history = packet["histories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|history| history["name"] == "single_lifetime")
        .unwrap();
    let setup = &history["input"]["setup"];
    let coords: [u16; 2] =
        std::array::from_fn(|i| history["input"]["center"][i].as_u64().unwrap() as u16);
    let physical = setup["geometry"]["allocated"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["cell"] == serde_json::json!(coords))
        .unwrap();
    let tile_id = physical["tile"].as_u64().unwrap() as u16;
    let sub_tile = physical["subtile"].as_u64().unwrap() as u8;
    let root = PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
    let mut assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let theater_name = setup["theater"]["source_value"].as_str().unwrap();
    let theater = load_theater(&mut assets, theater_name).unwrap();
    let extension = theater.extension;
    let mapping = setup["tmp"]["mappings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|mapping| mapping["tile_id"].as_u64() == Some(u64::from(tile_id)))
        .unwrap();
    let native_filename = format!(
        "{}{:02}.{extension}",
        mapping["file_name"].as_str().unwrap(),
        u64::from(tile_id) - mapping["base"].as_u64().unwrap() + 1
    );
    assert!(
        theater
            .lookup
            .filename(i32::from(tile_id))
            .unwrap()
            .eq_ignore_ascii_case(&native_filename),
        "production binding must select the original theater reader's material"
    );
    for source in setup["sources"].as_array().unwrap() {
        let name = source["name"].as_str().unwrap();
        assert_eq!(
            crate::util::sha256::sha256_hex(assets.get_ref(name).unwrap()),
            source["sha256"].as_str().unwrap(),
            "native/production physical input {name}"
        );
    }
    for phase in ["baseline", "activated", "first_light_decay", "expired"] {
        let mut variants: Vec<_> = history["rasters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["phase"] == phase)
            .map(|row| row["material"]["file_index"].as_u64().unwrap())
            .collect();
        variants.sort_unstable();
        assert_eq!(
            variants,
            (0..u64::from(theater.lookup.total_file_count(tile_id))).collect::<Vec<_>>(),
            "{phase}: original draws must cover the complete physical family"
        );
    }
    let tiles = load_tile_images(
        &assets,
        &theater.lookup,
        &theater.iso_palette,
        &HashSet::from([TileKey {
            tile_id,
            sub_tile,
            variant: 0,
        }]),
    );
    assert!(!tiles.is_empty());
    let shp = crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref("SHROUD.SHP").unwrap())
        .unwrap();
    let (frames, frame_w, frame_h) = crate::render::shroud_buffer::extract_shp_brightness(&shp);
    let size: [u32; 2] = std::array::from_fn(|i| {
        packet["surface"][if i == 0 { "width" } else { "height" }]
            .as_u64()
            .unwrap() as u32
    });
    let gpu = Gpu::new();
    let mut renderers = [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ]
    .map(|format| {
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let atlas = crate::render::tile_atlas::build_atlas(&gpu.device, &gpu.queue, &batch, &tiles);
        (format, batch, atlas, InstanceBufferPool::new())
    });
    let mut lighting = MatchLighting::default();
    let mut a = None;
    let mut compared = Vec::new();
    visit_paid_deso_light_lifecycle(profile_path, |phase, scene, output| {
        if output.is_none() {
            assert_eq!(phase, Some("loaded"));
            assert_eq!(scene.sim().session().theater(), theater_name);
            assert!(scene.sim().radiation().is_empty());
            lighting.install(
                crate::map::lighting::CellLightGrid::new(),
                crate::map::lighting::parse_lighting(&scene.map.ini),
                2,
                Some((scene.sim().resolved_terrain().unwrap(), scene.sim())),
                None,
            );
            a = Some(ShroudBuffer::new(
                &gpu.device,
                &gpu.queue,
                size,
                [scene.sim().fog().width(), scene.sim().fog().height()],
                frames.clone(),
                [frame_w, frame_h],
                crate::render::shroud_buffer::SHROUD_EDGE_LUT,
            ));
        } else {
            lighting.apply_events(
                scene.sim().resolved_terrain().unwrap(),
                &output.unwrap().lighting_events,
            );
        }
        let Some(phase) = phase else {
            return;
        };
        let name = match phase {
            "loaded" => "baseline",
            "active" => "activated",
            "faded" => "first_light_decay",
            "expired" | "settled" => "expired",
            other => panic!("unexpected paid radiation phase {other}"),
        };
        let hash = scene.sim().state_hash();
        assert!(
            scene
                .runtime
                .simulation
                .prepare_fog_view_for("JIM-OBSERVER")
        );
        let terrain = scene.sim().resolved_terrain().unwrap();
        let live = terrain.cell(coords[0], coords[1]).unwrap();
        assert_eq!(terrain.presentation_tile(live), (tile_id, sub_tile));
        assert_eq!(u64::from(live.level), physical["level"].as_u64().unwrap());
        assert_eq!(
            u64::from(live.slope_type),
            physical["slope"].as_u64().unwrap()
        );
        let rows: Vec<_> = history["rasters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| {
                row["phase"] == name
                    && row["material"]["file_index"].as_u64() == Some(u64::from(live.variant))
            })
            .collect();
        assert_eq!(rows.len(), 1, "{phase}: native physical variant coverage");
        let row = rows[0];
        let input = &row["input"];
        assert!(
            theater
                .lookup
                .filename_for_variant(tile_id, live.variant)
                .unwrap()
                .eq_ignore_ascii_case(row["material"]["filename"].as_str().unwrap()),
            "{phase}: production/native selected physical material"
        );
        assert_eq!(
            profile(input),
            scene.sim().session().lighting().normal().into()
        );
        let light = lighting
            .grid()
            .cell_light_at((coords[0], coords[1]))
            .unwrap();
        assert_eq!(
            serde_json::json!(light.rgb_key),
            row["output"]["convert_rgb_key"],
            "{phase}"
        );
        for (actual, key) in [
            (light.top_scalar, "top_scalar"),
            (light.bottom_scalar, "bottom_scalar"),
            (light.common_scalar, "common_scalar"),
        ] {
            assert_eq!(
                i64::from(actual),
                row["output"][key].as_i64().unwrap(),
                "{phase} {key}"
            );
        }

        assert!(input.get("full_view").is_none());
        let point = iso_to_screen(coords[0], coords[1], 0);
        let mut camera = camera(size);
        camera.camera_pos = [
            point.0 - input["cell_point"][0].as_i64().unwrap() as f32,
            point.1
                - input["cell_point"][1].as_i64().unwrap() as f32
                - input["viewport_y"].as_i64().unwrap() as f32,
        ];
        let a = a.as_mut().unwrap();
        a.rebuild_submitted(
            &gpu.device,
            &gpu.queue,
            scene.sim().fog(),
            scene.sim().session().current_house().unwrap(),
            camera.camera_pos[0],
            camera.camera_pos[1],
            size[0],
            size[1],
            1.0,
            None,
            Default::default(),
        );
        let actual_a: Vec<_> = gpu
            .read_float_texels(a.gpu_source().0, [0, 0], size)
            .into_iter()
            .map(|pixel| (pixel[0] * 255.0).round() as u8)
            .collect();
        assert_eq!(actual_a, a_pixels(input, size), "{phase}: actual live A");
        let mut grid = build_terrain_grid_from_resolved(terrain, None);
        grid.cells.retain(|cell| [cell.rx, cell.ry] == coords);
        assert_eq!(grid.cells.len(), 1);
        for (format, batch, atlas, pool) in &mut renderers {
            let lookup = |tile_id, sub_tile, variant| {
                atlas
                    .get_uv(TileKey {
                        tile_id,
                        sub_tile,
                        variant,
                    })
                    .map(|uv| TilePlacement {
                        uv_origin: uv.uv_origin,
                        uv_size: uv.uv_size,
                        pixel_size: uv.pixel_size,
                        draw_offset: uv.draw_offset,
                    })
            };
            let instances = crate::render::terrain_instances::build_visible_instances(
                &grid,
                Some(lighting.grid()),
                camera.camera_pos[0],
                camera.camera_pos[1],
                size[0] as f32,
                size[1] as f32,
                Some(&lookup),
                Some(terrain),
                Vec::new(),
            );
            assert_eq!(instances.normal.len(), 1);
            pool.upload_on_device(
                &gpu.device,
                &gpu.queue,
                "tmp-clear-native",
                &instances.normal,
            );
            assert_tmp_raster(&gpu, batch, pool, atlas, a, camera, row, *format, size);
        }
        assert_eq!(
            scene.sim().state_hash(),
            hash,
            "{phase}: presentation is read-only"
        );
        compared.push(phase.to_owned());
    });
    assert_eq!(
        compared,
        ["loaded", "active", "faded", "expired", "settled"]
    );
}

fn assert_tmp_raster(
    gpu: &Gpu,
    batch: &mut BatchRenderer,
    pool: &InstanceBufferPool,
    atlas: &TileAtlas,
    a: &ShroudBuffer,
    camera: CameraUniform,
    row: &Value,
    format: wgpu::TextureFormat,
    size: [u32; 2],
) {
    let input = &row["input"];
    batch.bind_shroud(&gpu.device, Some(a));
    batch.write_camera(&gpu.queue, camera);
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let background = input["background"].as_u64().unwrap() as u16;
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &encoded(background, format).repeat((size[0] * size[1]) as usize),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: Some(size[1]),
        },
        extent(size),
    );
    assert_tmp_pass(
        gpu,
        batch,
        pool,
        atlas,
        (&color, &depth),
        row,
        format,
        size,
        false,
    );
}

fn assert_tmp_pass(
    gpu: &Gpu,
    batch: &BatchRenderer,
    pool: &InstanceBufferPool,
    atlas: &TileAtlas,
    targets: (&wgpu::Texture, &wgpu::Texture),
    row: &Value,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    reconstruct: bool,
) {
    let (color, depth) = targets;
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if !reconstruct {
        clear(
            &mut encoder,
            &cv,
            &dv,
            row["input"]["old_z"].as_u64().unwrap() as u16,
            wgpu::LoadOp::Load,
        );
    }
    {
        let mut pass = if reconstruct {
            crate::app::presentation::sidebar_render::begin_main_pass(&mut encoder, &cv, &dv)
        } else {
            crate::app::presentation::sidebar_render::begin_main_load_pass(&mut encoder, &cv, &dv)
        };
        let input = &row["input"];
        let clip: [u32; 4] = std::array::from_fn(|i| input["clip"][i].as_u64().unwrap() as u32);
        pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
        for _ in 0..input["repeat"].as_u64().unwrap() {

            if let Some((buffer, count)) = pool.get("tmp-clear-native") {
                batch.draw_with_buffer_zdepth(&mut pass, &atlas.zdepth_bind_group, buffer, count);
            }
        }
    }
    let reads = [gpu.read(&mut encoder, color), gpu.read(&mut encoder, depth)];
    let output = gpu.finish(encoder, &reads, size);
    assert_native_color_and_depth(&output, row, format, size);
}

struct RetailTmpMaterials {
    root: PathBuf,
    assets: AssetManager,
    theater: TheaterData,
    tile_id: u16,
    tiles: HashMap<TileKey, TileImage>,
}

fn retail_tmp_materials(packet: &Value, filename: &str, sub_tile: u8) -> RetailTmpMaterials {
    let root = PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
    let mut assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let theater = load_theater(&mut assets, "TEMPERATE").unwrap();
    let tile_id = (0..theater.lookup.len())
        .find(|index| {
            theater
                .lookup
                .filename(*index as i32)
                .is_some_and(|name| name.eq_ignore_ascii_case(filename))
        })
        .expect("stock theater must resolve the selected physical TMP") as u16;
    if filename == "clear01.tem" {
        assert_eq!(theater.rmg_tiles.clear_tile, Some(tile_id));
        assert_eq!(tile_id, 0);
        assert_eq!(theater.lookup.total_file_count(tile_id), 8);
    }
    if let Some(binding) = packet["inputs"].get("binding") {
        assert_eq!(u64::from(tile_id), binding["mapping"]["tile_id"]);
        assert_eq!(filename, binding["name"]);
        assert_eq!(
            u64::from(theater.lookup.total_file_count(tile_id)),
            binding["file_count"]
        );
    }
    for source in packet["inputs"]["sources"].as_array().unwrap() {
        let name = source["name"].as_str().unwrap();
        if let Some(outer) = source["outer"]
            .as_str()
            .filter(|name| name.ends_with(".mmx"))
        {

            let bytes = std::fs::read(root.join(outer)).unwrap();
            assert_eq!(
                crate::util::sha256::sha256_hex(&bytes),
                source["outer_sha256"]
            );
            let wrapper = crate::assets::mix_archive::MixArchive::from_bytes(bytes).unwrap();
            assert_eq!(
                crate::util::sha256::sha256_hex(wrapper.get_by_name(name).unwrap()),
                source["sha256"],
                "physical map entry {name}"
            );
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".tem")
            || matches!(
                lower.as_str(),
                "isotem.pal" | "temperat.pal" | "temperatmd.ini" | "xmp03t4.map" | "shroud.shp"
            ))
        {
            continue;
        }
        assert_eq!(
            crate::util::sha256::sha256_hex(assets.get_ref(name).unwrap()),
            source["sha256"].as_str().unwrap(),
            "physical native/production input {name}"
        );
    }
    let tiles = load_tile_images(
        &assets,
        &theater.lookup,
        &theater.iso_palette,
        &HashSet::from([TileKey {
            tile_id,
            sub_tile,
            variant: 0,
        }]),
    );
    assert_eq!(
        tiles.len(),
        usize::from(theater.lookup.total_file_count(tile_id))
    );
    RetailTmpMaterials {
        root,
        assets,
        theater,
        tile_id,
        tiles,
    }
}

fn assert_retail_tmp_rasters(packet: &Value, filename: &str, sub_tile: u8) {
    let RetailTmpMaterials {
        root,
        assets,
        theater,
        tile_id,
        tiles,
    } = retail_tmp_materials(packet, filename, sub_tile);
    if let Some(planes) = packet["rows"][0]["output"].get("plane_writes") {

        assert_eq!(planes["overlap_pixels"], 0);
        let tile = &tiles[&TileKey {
            tile_id,
            sub_tile,
            variant: 0,
        }];
        let opaque = tile.rgba.chunks_exact(4).filter(|p| p[3] != 0).count();
        assert_eq!(
            opaque as u64,
            planes["diamond_pixels"].as_u64().unwrap() + planes["extra_pixels"].as_u64().unwrap()
        );
    }

    let mut scenes = BTreeMap::new();
    for row in packet["rows"].as_array().unwrap() {
        let name = row["input"]["scene_map"].as_str().unwrap_or("XMP03T4.MAP");
        scenes.entry(name.to_owned()).or_insert_with(|| {
            let scene = crate::headless_scenario::load(&root, name, 0).unwrap();
            let hash = scene.sim().state_hash();
            let mut lighting = crate::app::presentation::lighting::MatchLighting::default();
            lighting.install(
                crate::map::lighting::CellLightGrid::new(),
                crate::map::lighting::parse_lighting(&scene.map.ini),
                2,
                Some((scene.sim().resolved_terrain().unwrap(), scene.sim())),
                None,
            );
            (scene, lighting, hash)
        });
    }
    let gpu = Gpu::new();
    let size: [u32; 2] = std::array::from_fn(|i| {
        packet["surface"][if i == 0 { "width" } else { "height" }]
            .as_u64()
            .unwrap() as u32
    });
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let atlas = crate::render::tile_atlas::build_atlas(&gpu.device, &gpu.queue, &batch, &tiles);
        let mut pool = InstanceBufferPool::new();
        for row in packet["rows"].as_array().unwrap() {
            let input = &row["input"];
            let scene_name = input["scene_map"].as_str().unwrap_or("XMP03T4.MAP");
            let (scene, match_lighting, _) = &scenes[scene_name];
            let coords: [u16; 2] =
                std::array::from_fn(|i| input["coords"][i].as_u64().unwrap() as u16);
            let level = input["level"].as_i64().unwrap() as u8;
            let actual_map = input.get("full_view").is_some();
            let component_terrain = (!actual_map).then(|| {

                let mut map = MapFile::from_bytes(assets.get_ref("XMP03T4.MAP").unwrap()).unwrap();
                map.header.width = u32::from(coords[0].max(coords[1]));
                map.header.height = map.header.width;
                map.cells = vec![MapCell {
                    legacy_ice_byte: 0,
                    rx: coords[0],
                    ry: coords[1],
                    tile_index: i32::from(tile_id),
                    sub_tile,
                    z: level,
                }];
                map.iso_map_pack_lookups.clear();
                map.overlays.clear();
                map.terrain_objects.clear();
                let table = input
                    .get("selector_table")
                    .unwrap_or(&packet["inputs"]["selector_table"]);
                let table: [u8; 64] = std::array::from_fn(|i| table[i].as_u64().unwrap() as u8);
                let mut cache = TileVariantSelectorCache::initialized_for_test(table);
                let mut unexpected_main_draw =
                    || panic!("warm process selector must not consume Main RNG");
                let mut selector = cache.begin_load(&mut unexpected_main_draw);
                let mut scenario_fill = |_low, _high| 0;
                ResolvedTerrainGrid::build_with_variant_selector(
                    &map,
                    Some(&theater),
                    Some(&assets),
                    None,
                    None,
                    None,
                    false,
                    0,
                    &mut scenario_fill,
                    &mut selector,
                )
            });
            let terrain = if actual_map {
                assert_eq!(scene.map.header.theater, "TEMPERATE");
                assert_eq!(
                    profile(input),
                    scene.sim().session().lighting().normal().into()
                );
                scene.sim().resolved_terrain().unwrap()
            } else {
                component_terrain.as_ref().unwrap()
            };
            let live = terrain.cell(coords[0], coords[1]).unwrap();
            assert_eq!(terrain.presentation_tile(live), (tile_id, sub_tile));
            if let Some(selected) = row["output"]["selected_file_index"].as_u64() {
                assert_eq!(u64::from(live.variant), selected);
            } else {

                assert!(input.get("full_view").is_some());
                assert!(row["draws"].as_array().unwrap().is_empty());
                assert!(row["output"]["runs"].as_array().unwrap().is_empty());
            }
            assert_eq!(live.level, level);
            let mut grid = build_terrain_grid_from_resolved(terrain, None);
            grid.cells.retain(|cell| [cell.rx, cell.ry] == coords);
            assert_eq!(grid.cells.len(), 1);
            let lights = if actual_map {
                match_lighting.grid().clone()
            } else {
                build_cell_light_grid_from_heights_and_units(
                    [((coords[0], coords[1]), level)],
                    profile(input),
                )
            };
            let light = lights.cell_light_at((coords[0], coords[1])).unwrap();
            let native_rgb: [i32; 3] = std::array::from_fn(|i| {
                row["output"]["convert_rgb_key"][i].as_i64().unwrap() as i32
            });
            assert_eq!(light.rgb_key, native_rgb, "{} common Cell hue", row["name"]);
            assert_eq!(
                i64::from(light.top_scalar),
                row["output"]["top_scalar"].as_i64().unwrap()
            );
            assert_eq!(
                i64::from(light.bottom_scalar),
                row["output"]["bottom_scalar"].as_i64().unwrap()
            );
            assert_eq!(
                i64::from(light.common_scalar),
                row["output"]["common_scalar"].as_i64().unwrap()
            );
            let point = iso_to_screen(coords[0], coords[1], 0);
            let mut camera = camera(size);
            if let Some(view) = input.get("full_view") {

                camera.camera_pos = [
                    view["view_origin"][0].as_i64().unwrap() as f32,
                    view["view_origin"][1].as_i64().unwrap() as f32 + 15.0,
                ];
                if input["cell_point"].is_array() {
                    assert_eq!(
                        [
                            point.0 - camera.camera_pos[0],
                            point.1 - camera.camera_pos[1]
                        ],
                        [
                            input["cell_point"][0].as_i64().unwrap() as f32,
                            input["cell_point"][1].as_i64().unwrap() as f32
                        ],
                        "original full-view projection reaches the same tile point"
                    );
                }
            } else {
                camera.camera_pos = [
                    point.0 - input["cell_point"][0].as_i64().unwrap() as f32,
                    point.1
                        - input["cell_point"][1].as_i64().unwrap() as f32
                        - input["viewport_y"].as_i64().unwrap() as f32,
                ];
            }
            let lookup = |tile_id, sub_tile, variant| {
                atlas
                    .get_uv(TileKey {
                        tile_id,
                        sub_tile,
                        variant,
                    })
                    .map(|uv| TilePlacement {
                        uv_origin: uv.uv_origin,
                        uv_size: uv.uv_size,
                        pixel_size: uv.pixel_size,
                        draw_offset: uv.draw_offset,
                    })
            };
            let instances = crate::render::terrain_instances::build_visible_instances(
                &grid,
                Some(&lights),
                camera.camera_pos[0],
                camera.camera_pos[1],
                size[0] as f32,
                size[1] as f32,
                Some(&lookup),
                Some(terrain),
                Vec::new(),
            );
            if row["output"]["selected_file_index"].as_u64().is_some() {
                assert_eq!(instances.normal.len(), 1);
            }
            pool.upload_on_device(
                &gpu.device,
                &gpu.queue,
                "tmp-clear-native",
                &instances.normal,
            );
            let a = ShroudBuffer::fixture(
                &gpu.device,
                &gpu.queue,
                size,
                camera.camera_pos,
                &a_pixels(input, size),
            );
            assert_tmp_raster(
                &gpu, &mut batch, &pool, &atlas, &a, camera, row, format, size,
            );
        }
    }
    for (scene, _, hash) in scenes.values() {
        assert_eq!(scene.sim().state_hash(), *hash);
    }
}
