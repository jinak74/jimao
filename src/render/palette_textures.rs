use crate::assets::pal_file::Palette;
use crate::render::gpu::GpuContext;
use crate::rules::house_colors::{
    HouseColorIndex, HouseColorRamps, NO_REMAP, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF,
};

pub const HOUSE_RAMP_ROWS: u32 = 256;

pub const PALETTE_ENTRIES: u32 = 256;

pub const RAMP_SIZE: u32 = 16;

pub struct PaletteSet {

    pub palette_tex: wgpu::Texture,
    pub palette_view: wgpu::TextureView,

    pub house_ramp_tex: wgpu::Texture,
    pub house_ramp_view: wgpu::TextureView,

    pub bind_group: wgpu::BindGroup,
    pub bind_group_layout: wgpu::BindGroupLayout,

    pub sampler: wgpu::Sampler,
}

impl PaletteSet {

    pub fn new(
        gpu: &GpuContext,
        palette: &Palette,
        global_palette: &Palette,
        ramps: &HouseColorRamps,
        houses: &[HouseColorIndex],
    ) -> Self {
        Self::new_on_device(
            &gpu.device,
            &gpu.queue,
            palette,
            global_palette,
            ramps,
            houses,
        )
    }

    pub(crate) fn new_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        palette: &Palette,
        global_palette: &Palette,
        ramps: &HouseColorRamps,
        houses: &[HouseColorIndex],
    ) -> Self {
        let mut palette_bytes = palette.to_rgba_bytes();
        palette_bytes.extend(global_palette.to_rgba_bytes());
        let palette_tex: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("voxel_palette_tex"),
            size: wgpu::Extent3d {
                width: PALETTE_ENTRIES,
                height: 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &palette_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &palette_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(PALETTE_ENTRIES * 4),
                rows_per_image: Some(2),
            },
            wgpu::Extent3d {
                width: PALETTE_ENTRIES,
                height: 2,
                depth_or_array_layers: 1,
            },
        );
        let palette_view: wgpu::TextureView = palette_tex.create_view(&Default::default());

        let house_ramp_bytes: Vec<u8> = build_house_ramp_bytes(palette, ramps, houses);
        let house_ramp_tex: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("voxel_house_ramp_tex"),
            size: wgpu::Extent3d {
                width: RAMP_SIZE,
                height: HOUSE_RAMP_ROWS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &house_ramp_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &house_ramp_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(RAMP_SIZE * 4),
                rows_per_image: Some(HOUSE_RAMP_ROWS),
            },
            wgpu::Extent3d {
                width: RAMP_SIZE,
                height: HOUSE_RAMP_ROWS,
                depth_or_array_layers: 1,
            },
        );
        let house_ramp_view: wgpu::TextureView = house_ramp_tex.create_view(&Default::default());

        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("voxel_palette_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("voxel_palette_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                        count: None,
                    },
                ],
            });

        let bind_group: wgpu::BindGroup = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("voxel_palette_bg"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&palette_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&house_ramp_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        Self {
            palette_tex,
            palette_view,
            house_ramp_tex,
            house_ramp_view,
            bind_group,
            bind_group_layout,
            sampler,
        }
    }
}

fn build_house_ramp_bytes(
    palette: &Palette,
    ramps: &HouseColorRamps,
    houses: &[HouseColorIndex],
) -> Vec<u8> {
    let row_bytes: usize = (RAMP_SIZE * 4) as usize;
    let mut out: Vec<u8> = vec![0u8; (HOUSE_RAMP_ROWS * RAMP_SIZE * 4) as usize];

    for (i, c) in palette.colors()[16..16 + RAMP_SIZE as usize]
        .iter()
        .enumerate()
    {
        let off = i * 4;
        out[off] = c.r;
        out[off + 1] = c.g;
        out[off + 2] = c.b;
        out[off + 3] = 255;
    }

    for &house in houses {
        if house == NO_REMAP {
            continue;
        }
        let row: usize = house.0 as usize + 1;
        if row >= HOUSE_RAMP_ROWS as usize {
            continue;
        }
        let row_start: usize = row * row_bytes;
        let ramp = ramps.ramp(house);
        for (i, c) in ramp.iter().enumerate() {
            let off: usize = row_start + i * 4;
            out[off] = c.r;
            out[off + 1] = c.g;
            out[off + 2] = c.b;
            out[off + 3] = 255;
        }
    }

    for relation in [RELATION_SELF, RELATION_ALLY, RELATION_ENEMY] {
        let row: usize = relation.0 as usize + 1;
        let row_start: usize = row * row_bytes;
        for (j, c) in ramps.ramp(relation).iter().enumerate() {
            let off: usize = row_start + j * 4;
            out[off] = c.r;
            out[off + 1] = c.g;
            out[off + 2] = c.b;
            out[off + 3] = 255;
        }
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::assets::pal_file::Color;

    fn dummy_palette() -> Palette {
        Palette::from_rgb(|i| {
            if (16..32).contains(&i) {
                [i, 100, 200]
            } else {
                [0, 0, 0]
            }
        })
    }

    fn test_ramps() -> HouseColorRamps {
        let schemes: Vec<crate::rules::color_scheme::ColorSchemeEntry> = (0..16u8)
            .map(|i| crate::rules::color_scheme::ColorSchemeEntry {
                name: format!("S{i}"),
                hsv: [i.wrapping_mul(15), 200, 240],
            })
            .collect();
        HouseColorRamps::from_schemes(&schemes)
    }

    fn assert_row_matches(bytes: &[u8], row: usize, ramp: &[Color; RAMP_SIZE as usize]) {
        let row_bytes: usize = (RAMP_SIZE * 4) as usize;
        let row_start = row * row_bytes;
        for (i, c) in ramp.iter().enumerate() {
            let off = row_start + i * 4;
            assert_eq!(bytes[off], c.r, "row {row} r at i={i}");
            assert_eq!(bytes[off + 1], c.g, "row {row} g at i={i}");
            assert_eq!(bytes[off + 2], c.b, "row {row} b at i={i}");
            assert_eq!(bytes[off + 3], 255, "row {row} a at i={i}");
        }
    }

    #[test]
    fn build_house_ramp_row0_mirrors_theater_palette_range() {
        let pal: Palette = dummy_palette();
        let bytes: Vec<u8> = build_house_ramp_bytes(&pal, &HouseColorRamps::default(), &[]);
        for i in 0..RAMP_SIZE as usize {
            let off: usize = i * 4;
            assert_eq!(bytes[off], (16 + i) as u8, "row 0 r at i={}", i);
            assert_eq!(bytes[off + 1], 100);
            assert_eq!(bytes[off + 2], 200);
            assert_eq!(bytes[off + 3], 255);
        }
    }

    #[test]
    fn build_house_ramp_rows_are_value_indexed() {

        let pal: Palette = dummy_palette();
        let ramps = test_ramps();
        let houses = [HouseColorIndex(1), HouseColorIndex(5), HouseColorIndex(10)];
        let bytes: Vec<u8> = build_house_ramp_bytes(&pal, &ramps, &houses);
        for &hc in &houses {
            assert_row_matches(&bytes, hc.0 as usize + 1, ramps.ramp(hc));
        }

        let row_bytes: usize = (RAMP_SIZE * 4) as usize;
        let row4_start = 4 * row_bytes;
        for i in 0..row_bytes {
            assert_eq!(bytes[row4_start + i], 0, "row 4 byte {} not zero", i);
        }
    }

    #[test]
    fn build_house_ramp_keeps_entries_past_the_thirty_second() {
        let pal: Palette = dummy_palette();
        let schemes: Vec<crate::rules::color_scheme::ColorSchemeEntry> = (0..255u8)
            .map(|i| crate::rules::color_scheme::ColorSchemeEntry {
                name: format!("S{i}"),
                hsv: [i, 200, 240],
            })
            .collect();
        let ramps = HouseColorRamps::from_schemes(&schemes);
        for hc in [HouseColorIndex(41), HouseColorIndex(254)] {
            assert!(ramps.ramp(hc).iter().any(|c| c.r | c.g | c.b != 0));
            let bytes = build_house_ramp_bytes(&pal, &ramps, &[hc]);
            assert_row_matches(&bytes, hc.0 as usize + 1, ramps.ramp(hc));
        }
    }

    #[test]
    fn build_house_ramp_skips_no_remap() {

        let pal: Palette = dummy_palette();
        let ramps = test_ramps();
        let bytes: Vec<u8> = build_house_ramp_bytes(&pal, &ramps, &[NO_REMAP]);
        let row_bytes: usize = (RAMP_SIZE * 4) as usize;
        let relation_rows = [
            RELATION_SELF.0 as usize + 1,
            RELATION_ALLY.0 as usize + 1,
            RELATION_ENEMY.0 as usize + 1,
        ];
        for row in 1..HOUSE_RAMP_ROWS as usize {
            if relation_rows.contains(&row) {
                continue;
            }
            let start = row * row_bytes;
            for byte in &bytes[start..start + row_bytes] {
                assert_eq!(*byte, 0, "NO_REMAP wrote a per-house row");
            }
        }
    }
}
