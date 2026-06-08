use std::collections::HashMap;

use crate::map::theater::{TileImage, TileKey};
use crate::render::atlas_growth;
use crate::render::batch::BatchRenderer;
use crate::render::batch::BatchTexture;
use crate::util::lookup_hash::LookupMap;

const TILE_PADDING: u32 = 1;

#[derive(Debug, Clone, Copy)]
pub struct TileUV {

    pub uv_origin: [f32; 2],

    pub uv_size: [f32; 2],

    pub pixel_size: [f32; 2],

    pub draw_offset: [f32; 2],
}

pub struct TileAtlas {

    pub texture: BatchTexture,

    pub depth_texture_view: wgpu::TextureView,

    pub zdepth_bind_group: wgpu::BindGroup,

    uv_map: LookupMap<TileKey, TileUV>,

    hd: Option<crate::render::hd_terrain::RgbaTwin>,
}

impl TileAtlas {

    pub(crate) fn bind_hd_twin(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        on: bool,
    ) {
        let Some(twin) = self.hd.as_mut() else {
            return;
        };
        let depth = &self.depth_texture_view;
        twin.bind(device, queue, &mut self.zdepth_bind_group, on, |hd| {
            batch.create_zdepth_hd_bind_group(device, hd, depth)
        });
    }

    pub fn get_uv(&self, key: TileKey) -> Option<TileUV> {
        self.uv_map.get(&key).copied()
    }

    pub fn tile_count(&self) -> usize {
        self.uv_map.len()
    }
}

pub fn build_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    tiles: &HashMap<TileKey, TileImage>,
) -> TileAtlas {
    if tiles.is_empty() {
        let rgba: Vec<u8> = vec![0u8; 4];
        let texture: BatchTexture =
            batch.create_encoded_texture_on_device(device, queue, &rgba, 1, 1);
        let depth_texture_view = create_r8_texture(device, queue, &[0u8], 1, 1);
        let zdepth_bind_group =
            batch.create_zdepth_bind_group_on_device(device, &texture.view, &depth_texture_view);
        return TileAtlas {
            texture,
            depth_texture_view,
            zdepth_bind_group,
            uv_map: LookupMap::default(),
            hd: None,
        };
    }

    let sorted_keys = packing_order(tiles.keys().copied());
    let sizes: Vec<[u32; 2]> = sorted_keys
        .iter()
        .map(|key| [tiles[key].width, tiles[key].height])
        .collect();
    let max_texture_dim: u32 = device.limits().max_texture_dimension_2d;
    let plan = atlas_growth::plan_initial_shelves(
        &sizes,
        atlas_growth::InitialShelfPolicy {
            padding: TILE_PADDING,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let atlas_width = plan.width;
    let used_height = plan.single_page_height();
    if used_height > max_texture_dim {

        log::warn!(
            "Tile atlas height {} exceeds GPU limit {} even at max width {}",
            used_height,
            max_texture_dim,
            atlas_width
        );
    }

    let atlas_height = used_height.min(max_texture_dim).max(1);
    let atlas_width = atlas_width.max(1);
    let mut left_out = 0usize;

    let mut rgba: Vec<u8> = vec![0u8; (atlas_width * atlas_height * 4) as usize];
    let mut depth_buf: Vec<u8> = vec![0u8; (atlas_width * atlas_height) as usize];
    let mut uv_map: LookupMap<TileKey, TileUV> =
        LookupMap::with_capacity_and_hasher(plan.placements.len(), Default::default());
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let mut pictures = Vec::with_capacity(plan.placements.len());

    for placed in &plan.placements {
        let [px, py] = placed.origin;
        let key = sorted_keys[placed.index];
        let tile: &TileImage = &tiles[&key];
        if py.saturating_add(tile.height) > atlas_height
            || px.saturating_add(tile.width) > atlas_width
        {
            left_out += 1;
            continue;
        }
        blit_tile(&mut rgba, atlas_width, px, py, tile);
        blit_depth(&mut depth_buf, atlas_width, px, py, tile);
        if tile.rgba.len() == (tile.width * tile.height * 4) as usize {
            pictures.push(([px, py], [tile.width, tile.height]));
        }

        uv_map.insert(
            key,
            TileUV {
                uv_origin: [px as f32 / aw, py as f32 / ah],
                uv_size: [tile.width as f32 / aw, tile.height as f32 / ah],
                pixel_size: [tile.width as f32, tile.height as f32],
                draw_offset: [tile.offset_x as f32, tile.offset_y as f32],
            },
        );
    }

    log::info!(
        "Tile atlas: {}x{} px ({:.1} MB), {} tiles (shelf-packed)",
        atlas_width,
        atlas_height,
        (atlas_width as u64 * atlas_height as u64 * 4) as f64 / (1024.0 * 1024.0),
        uv_map.len()
    );

    let texture: BatchTexture =
        batch.create_encoded_texture_on_device(device, queue, &rgba, atlas_width, atlas_height);
    if left_out > 0 {
        log::error!(
            "Tile atlas: {left_out} tiles past the {atlas_width}x{atlas_height} px page this GPU allows are left out"
        );
    }
    let depth_texture_view =
        create_r8_texture(device, queue, &depth_buf, atlas_width, atlas_height);
    let zdepth_bind_group =
        batch.create_zdepth_bind_group_on_device(device, &texture.view, &depth_texture_view);
    log::info!(
        "Tile depth atlas: {}x{} R8 ({:.1} KB)",
        atlas_width,
        atlas_height,
        (atlas_width as u64 * atlas_height as u64) as f64 / 1024.0,
    );

    let hd = crate::render::hd_art::pack_available()
        .then(|| {
            crate::render::hd_terrain::RgbaTwin::new(
                "tile atlas",
                rgba,
                [atlas_width, atlas_height],
                pictures,
                [255, 0, 255],
            )
        })
        .flatten();
    TileAtlas {
        texture,
        depth_texture_view,
        zdepth_bind_group,
        uv_map,
        hd,
    }
}

fn create_r8_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("Tile Depth Atlas R8"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        data,
    );
    texture.create_view(&Default::default())
}

fn blit_depth(depth_buf: &mut [u8], atlas_width: u32, px: u32, py: u32, tile: &TileImage) {
    for y in 0..tile.height {
        let src_start: usize = (y * tile.width) as usize;
        let src_end: usize = src_start + tile.width as usize;
        let dst_start: usize = ((py + y) * atlas_width + px) as usize;
        let dst_end: usize = dst_start + tile.width as usize;
        if src_end <= tile.depth.len() && dst_end <= depth_buf.len() {
            depth_buf[dst_start..dst_end].copy_from_slice(&tile.depth[src_start..src_end]);
        }
    }
}

fn blit_tile(rgba: &mut [u8], atlas_width: u32, px: u32, py: u32, tile: &TileImage) {
    for y in 0..tile.height {
        let src_start: usize = (y * tile.width * 4) as usize;
        let src_end: usize = src_start + (tile.width * 4) as usize;
        let dst_start: usize = (((py + y) * atlas_width + px) * 4) as usize;
        let dst_end: usize = dst_start + (tile.width * 4) as usize;
        if src_end <= tile.rgba.len() && dst_end <= rgba.len() {
            rgba[dst_start..dst_end].copy_from_slice(&tile.rgba[src_start..src_end]);
        }
    }
}

fn packing_order(keys: impl IntoIterator<Item = TileKey>) -> Vec<TileKey> {
    let mut keys: Vec<TileKey> = keys.into_iter().collect();
    keys.sort_by_key(|key| (key.tile_id, key.sub_tile, key.variant));
    keys
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn variants_of_one_sub_tile_pack_in_variant_order() {
        let key = |tile_id, sub_tile, variant| TileKey {
            tile_id,
            sub_tile,
            variant,
        };
        assert_eq!(
            packing_order([key(4, 1, 2), key(4, 1, 0), key(3, 9, 1), key(4, 1, 1)]),
            [key(3, 9, 1), key(4, 1, 0), key(4, 1, 1), key(4, 1, 2)]
        );
    }
}
