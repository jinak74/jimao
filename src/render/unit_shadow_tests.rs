use super::super::{BatchRenderer, CachedUnitSprite, UnitAtlas, VxlLayer};
use super::*;

#[test]
#[ignore = "requires extracted original parts in JIMAO_SHADOW_PROBE_DIR"]
fn stock_shadow_mask_uses_production_part_pixels_and_offsets() {
    use crate::assets::{hva_file::HvaFile, vpl_file::VplFile, vxl_file::VxlFile};
    use crate::render::vxl_raster::{self, VxlRenderParams};
    let root = std::path::PathBuf::from(
        std::env::var_os("JIMAO_SHADOW_PROBE_DIR").expect("set rendering-parity root"),
    );
    let vpl = VplFile::from_bytes(
        &std::fs::read(root.join("grizzly-raster-proof/extract/voxels.vpl")).unwrap(),
    )
    .unwrap();
    for (model, folder) in [("GTNK", "aligned-native"), ("HTNK", "rhino-neutral-native")] {
        for step in (0..32u8).step_by(4) {
            let mut body = vec![0; 65536];
            for suffix in ["", "TUR", "BARL"] {
                let base = if model == "GTNK" && suffix.is_empty() {
                    root.join("grizzly-raster-proof/extract/gtnk")
                } else {
                    root.join("grizzly-part-composition/extract")
                        .join(format!("{model}{suffix}"))
                };
                let vxl = VxlFile::from_bytes(&std::fs::read(base.with_extension("VXL")).unwrap())
                    .unwrap();
                let hva = HvaFile::from_bytes(&std::fs::read(base.with_extension("HVA")).unwrap())
                    .unwrap();
                let sprite = vxl_raster::render_vxl(
                    &vxl,
                    Some(&hva),
                    &VxlRenderParams {
                        facing: step * 8,
                        ..Default::default()
                    },
                    Some(&vpl),
                );

                composite_mask_part(
                    &mut body,
                    &sprite.palette_indices,
                    sprite.width,
                    sprite.height,
                    [128 + sprite.offset_x as i32, 128 + sprite.offset_y as i32],
                );
            }
            let native = std::fs::read(
                root.join("grizzly-part-composition")
                    .join(folder)
                    .join(format!("{step:02}.bin")),
            )
            .unwrap();
            assert_eq!(
                body.iter()
                    .zip(native)
                    .filter(|(a, b)| (**a != 0) != (*b != 0))
                    .count(),
                0,
                "{model} {step} all body mask pixels"
            );
        }
    }
    eprintln!(
        "16 original Unit composed masks match current production part offsets/nonzero pixels"
    );
}

fn sample_indices(
    gpu: &crate::render::terrain_draw_gpu_tests::Gpu,
    atlas: &UnitAtlas,
    key: &UnitSpriteKey,
) -> Vec<u8> {
    let entry = atlas.get(key).unwrap();
    let texture = &atlas.pages[entry.page].texture;
    let origin = [
        (entry.uv_origin[0] * texture.width as f32).round() as u32,
        (entry.uv_origin[1] * texture.height as f32).round() as u32,
    ];
    gpu.read_uint_texels(&texture.view, origin, entry.pixel_size.map(|v| v as u32))
}

#[test]
#[ignore = "requires GPU; actual atlas placement/upload, mask first fill/hit and a later picture"]
fn shadow_first_fill_hits_and_later_pictures_keep_payloads() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let make = |layer, pixels: Vec<u8>, width, height, offset: [f32; 2]| CachedUnitSprite {
        key: UnitSpriteKey {
            type_id: "generated".into(),
            turret_index: 0,
            facing: 0,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        },
        pixels,
        width,
        height,
        offset_x: offset[0],
        offset_y: offset[1],
        native_draw_bounds: Some([
            offset[0] as i32,
            offset[1] as i32,
            width as i32,
            height as i32,
        ]),
        shadow_center: None,
        pool_bytes: 0,
        hd: None,
    };
    let cache = vec![
        make(
            VxlLayer::Body,
            vec![33, 0, 33, 0, 0, 33, 0, 33],
            4,
            2,
            [-2., -1.],
        ),
        make(VxlLayer::Shadow, vec![1; 24], 6, 4, [-3., -2.]),
    ];
    let shadow_key = cache[1].key.clone();
    let body_key = cache[0].key.clone();
    let mut atlas = UnitAtlas::from_test_sprites(cache);
    let body = atlas.get(&body_key).unwrap();
    assert!(atlas.prepare_native_shadow(&shadow_key, 0, [(body, [0., 0.])]));
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    let expected = vec![
        1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 1, 1, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    ];
    assert_eq!(sample_indices(&gpu, &atlas, &shadow_key), expected);
    let bomb = std::iter::from_fn(|| -> Option<(UnitSpriteEntry, [f32; 2])> {
        panic!("cache hit read new body")
    });
    assert!(atlas.prepare_native_shadow(&shadow_key, 0, bomb));

    let resident_shadow = atlas.get(&shadow_key).unwrap();
    let turret = make(VxlLayer::Turret, vec![57; 320], 40, 8, [-20., -4.]);
    let turret_key = turret.key.clone();
    atlas.place_test_sprite(turret);
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    let grown_shadow = atlas.get(&shadow_key).unwrap();
    assert_eq!(
        (grown_shadow.page, grown_shadow.uv_origin),
        (resident_shadow.page, resident_shadow.uv_origin)
    );
    assert_eq!(atlas.get(&turret_key).unwrap().page, resident_shadow.page);
    assert!(atlas.prepare_native_shadow(&shadow_key, 0, []));
    assert_eq!(sample_indices(&gpu, &atlas, &shadow_key), expected);
    assert_eq!(
        sample_indices(&gpu, &atlas, &body_key),
        vec![33, 0, 33, 0, 0, 33, 0, 33]
    );
    assert_eq!(sample_indices(&gpu, &atlas, &turret_key), vec![57; 320]);
    let start = std::time::Instant::now();
    for _ in 0..20_000 {
        assert!(atlas.prepare_native_shadow(&shadow_key, 0, []));
    }
    eprintln!(
        "20k stable shadow cache-hit CPU lookup: {:?}; no mask reads/uploads",
        start.elapsed()
    );
}

#[test]
fn shadow_sources_are_found_by_placement_and_key() {
    let key = |layer| UnitSpriteKey {
        type_id: "indexed".into(),
        turret_index: 0,
        facing: 0,
        layer,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let sprite = |layer, pixels: Vec<u8>| CachedUnitSprite {
        key: key(layer),
        pixels,
        width: 2,
        height: 2,
        offset_x: 0.,
        offset_y: 0.,
        native_draw_bounds: Some([0, 0, 2, 2]),
        shadow_center: None,
        pool_bytes: 0,
        hd: None,
    };
    let atlas = UnitAtlas::from_test_sprites(vec![
        sprite(VxlLayer::Body, vec![7, 0, 0, 7]),
        sprite(VxlLayer::Shadow, vec![0, 9, 9, 0]),
    ]);
    let shadow = atlas.get(&key(VxlLayer::Shadow)).unwrap();

    let mut body = vec![0u8; 65536];
    assert!(atlas.stamp_shadow_part(&mut body, &shadow, [10, 20]));
    let stamped = [20 * 256 + 10, 20 * 256 + 11, 21 * 256 + 10, 21 * 256 + 11].map(|i| body[i]);
    assert_eq!(stamped, [0, 1, 1, 0]);
    let elsewhere = UnitSpriteEntry {
        page: shadow.page + 1,
        ..shadow
    };
    assert!(!atlas.stamp_shadow_part(&mut body, &elsewhere, [0, 0]));
    let resident = atlas.resident.borrow();
    let template = resident.rendered_by_key(&key(VxlLayer::Body)).unwrap();
    assert_eq!(template.pixels, [7, 0, 0, 7]);
}
