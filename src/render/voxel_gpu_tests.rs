use std::collections::BTreeSet;

use super::*;
use crate::render::batch::BatchRenderer;
use crate::render::terrain_draw_gpu_tests::Gpu;
use crate::render::vxl_raster::{self, BodyTilt, VxlRenderParams, VxlSprite};
use crate::rules::voxel_asset_catalog::VoxelPart;

const PAGE: u32 = 1024;

const CELL: u32 = 257;

fn draw(
    gpu: &Gpu,
    batch: &BatchRenderer,
    raster: &mut VoxelGpu,
    images: &[(GpuImage, [u32; 2])],
    vpl: Option<&VplFile>,
) -> Vec<Vec<u8>> {
    let corner = |index: usize| [(index % 3) as u32 * CELL, (index / 3) as u32 * CELL];
    let mut read = Vec::new();
    for chunk in images.chunks(9) {
        let page = batch.create_unit_page_texture(&gpu.device, PAGE, PAGE);
        let pass = PagePass {
            target: &page.view,
            images: chunk
                .iter()
                .enumerate()
                .map(|(index, (image, _))| (corner(index), image))
                .collect(),
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        raster.encode(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            [PAGE; 2],
            &[pass],
            vpl,
        );
        gpu.queue.submit([encoder.finish()]);
        let texels = gpu.read_uint_texels(&page.view, [0, 0], [3 * CELL, 3 * CELL]);
        for (index, (_, [width, height])) in chunk.iter().enumerate() {
            let [x, y] = corner(index);
            read.push(
                (y..y + height)
                    .flat_map(|row| {
                        let at = (row * 3 * CELL + x) as usize;
                        texels[at..at + *width as usize].iter().copied()
                    })
                    .collect(),
            );
        }
    }
    read
}

fn crop(sprite: &VxlSprite) -> [u32; 2] {
    [sprite.width, sprite.height]
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn buffered_stores_cross_native_rows_clip_and_keep_the_last_colour() {
    let word = |address: u16, colour: u8| u32::from(address) | (u32::from(colour) << 16);
    let first = GpuImage::buffered(
        [0, 0, 256, 256],
        vec![
            word(0xfffe, 9),
            word(0x00ff, 22),
            word(0xffff, 77),
            word(0x00fe, 0),
        ],
    );
    let second = GpuImage::buffered(
        [34, 17, 3, 1],
        vec![word(17 * 256 + 33, 18), word(17 * 256 + 35, 51)],
    );
    let empty = GpuImage::buffered([2, 2, 3, 1], Vec::new());
    let mut whole = vec![0; 65536];
    whole[0x0100] = 22;
    whole[0xfffe] = 9;
    whole[0xffff] = 77;
    let expected = [whole, vec![18, 51, 51], vec![0; 3]];
    let images = [(first, [256, 256]), (second, [3, 1]), (empty, [3, 1])];
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let read = draw(&gpu, &batch, &mut VoxelGpu::default(), &images, None);
    for ((pixels, (image, _)), expected) in read.into_iter().zip(&images).zip(expected) {
        assert_eq!(pixels, expected, "GPU pose page");
        assert_eq!(image.buffered_indices().unwrap(), expected, "CPU body mask");
    }
}

#[test]
#[ignore = "requires a wgpu adapter and retail assets"]
fn buffered_retail_hull_matches_the_native_raster_on_stale_depth() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let part = VoxelPart::load(&assets, "DRED", false).expect("retail Dreadnought hull");
    let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap()).unwrap();
    let params = VxlRenderParams {
        facing: 96,
        use_buffer: true,
        ..Default::default()
    };
    let program =
        vxl_raster::BufferedVoxelRaster::prepare(part.vxl(), part.hva(), &params, Some(&vpl))
            .unwrap();
    let mut depth: Box<vxl_raster::DepthMap> = Box::new([0; 65536]);

    for row in depth.chunks_exact_mut(256).step_by(3) {
        row.fill(255);
    }
    let mut reference_depth = depth.clone();
    let expected = vxl_raster::render_vxl_on(
        part.vxl(),
        part.hva(),
        &params,
        Some(&vpl),
        Some(&mut reference_depth),
    );
    let mut stores = Vec::new();
    program.apply(&mut depth, Some(&mut stores));
    assert!(!stores.is_empty());
    let [_, _, x, y, width, height] = program.rect();
    let image = GpuImage::buffered([x, y, width, height], stores);
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    assert_eq!(
        draw(
            &gpu,
            &batch,
            &mut VoxelGpu::default(),
            &[(image, crop(&expected))],
            Some(&vpl)
        )[0],
        expected.palette_indices,
    );
}

#[test]
#[ignore = "requires a wgpu adapter and retail assets"]
fn retail_paints_match_the_cpu_raster_in_every_orientation() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap()).unwrap();
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let mut raster = VoxelGpu::default();
    let mut images = Vec::new();
    let mut expected = Vec::new();
    let mut orientations = BTreeSet::new();
    for name in ["MTNK", "ZEP", "ORCA", "DRED"] {
        let part = VoxelPart::load(&assets, name, false).unwrap();
        for facing in (0..=255u8).step_by(32) {
            for tilt in [
                BodyTilt::Fly([0.0, 0.0]),
                BodyTilt::Fly([0.4, -0.3]),
                BodyTilt::Fly([2.6, 0.2]),
                BodyTilt::Fly([3.1, 1.0]),
                BodyTilt::Rocket(1.2),
            ] {
                let params = VxlRenderParams {
                    facing,
                    body_tilt: Some(tilt),
                    ..VxlRenderParams::default()
                };
                let image = vxl_raster::voxel_image(part.vxl(), part.hva(), &params, Some(&vpl));
                let admitted = raster
                    .admit(&image, Some(&vpl))
                    .unwrap_or_else(|| panic!("{name} {facing} {tilt:?} draws on the GPU"));
                let GpuImage::Paint { sections, .. } = &admitted else {
                    unreachable!("a paint");
                };
                orientations.extend(sections.iter().map(|(_, params)| {
                    (
                        params.column_steps[1] < 0,
                        params.column_steps[2] < 0,
                        params.reverse,
                    )
                }));
                let sprite = vxl_raster::render_vxl(part.vxl(), part.hva(), &params, Some(&vpl));
                images.push((admitted, crop(&sprite)));
                expected.push(((name, facing, tilt), sprite.palette_indices));
            }
        }
    }
    assert_eq!(orientations.len(), 8, "{orientations:?}");
    let read = draw(&gpu, &batch, &mut raster, &images, Some(&vpl));
    for ((case, pixels), gpu_pixels) in expected.iter().zip(read) {
        assert_eq!(&gpu_pixels, pixels, "{case:?}");
    }
}
