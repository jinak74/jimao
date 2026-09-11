use crate::util::lookup_hash::LookupMap;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::map::overlay::{OverlayEntry, TerrainObject};
use crate::render::atlas_growth;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::overlay_assets::resolve_overlay_name_for_render;
use crate::rules::art_data::{self, ArtRegistry};
use crate::rules::crate_rules::CrateRules;
use crate::rules::effect_asset_catalog::load_overlay_shape;
use crate::rules::overlay_types::{
    OverlayTypeFlags, OverlayTypeRegistry, is_bridge_overlay_index, is_high_bridge_index,
    native_mark_overlay_data,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::tiberium_type::TiberiumTypeRegistry;

#[path = "overlay_zshape.rs"]
mod zshape;
pub(crate) use zshape::OverlayShapeRequest;
use zshape::OverlayZShapes;

const WALL_CONNECTIVITY_FRAMES: u32 = 16;

const MAX_OVERLAY_FRAME_COUNT: u32 = 256;

pub const CRATE_BODY_FRAME: u8 = 0;

fn wall_body_frame_count(damage_levels: i32) -> u32 {
    (damage_levels.max(1) as u32)
        .saturating_mul(WALL_CONNECTIVITY_FRAMES)
        .min(MAX_OVERLAY_FRAME_COUNT)
}

fn resolve_body_frame(requested: u8, frame_sizes: &[(u16, u16)]) -> Option<usize> {
    let requested_idx: usize = requested as usize;
    let (width, height) = frame_sizes.get(requested_idx).copied()?;
    (width > 0 && height > 0).then_some(requested_idx)
}

pub const SMUDGE_KEY_PREFIX: &str = "__smudge::";

const TIBERIUM_IMAGE_PREFIX: &str = "__tiberium::";

pub fn tiberium_image_key(name: &str, frame: i32) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("{TIBERIUM_IMAGE_PREFIX}{name}"),
        frame,
    }
}

fn overlay_body_key(name: String, frame: i32, tiberium: bool) -> OverlaySpriteKey {
    if tiberium {
        tiberium_image_key(&name, frame)
    } else {
        OverlaySpriteKey { name, frame }
    }
}

pub fn terrain_body_key(name: &str, frame: i32) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("__terrain::{}", name.to_uppercase()),
        frame,
    }
}

pub fn terrain_shadow_key(name: &str, frame: i32) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("__terrain_shadow::{}", name.to_uppercase()),
        frame,
    }
}

pub fn rubble_key(shp: &str, frame: u16) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: rubble_image_name(shp),
        frame: i32::from(frame as u8),
    }
}

pub(crate) fn rubble_image_name(shp: &str) -> String {
    format!("__rubble::{}", shp.to_uppercase())
}

pub fn smudge_key(name: &str) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("{}{}", SMUDGE_KEY_PREFIX, name.to_uppercase()),
        frame: 0,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OverlaySpriteKey {

    pub name: String,

    pub frame: i32,
}

fn runtime_low_bridge_sprite_keys(
    overlays: &[OverlayEntry],
    overlay_registry: &OverlayTypeRegistry,
) -> HashSet<OverlaySpriteKey> {
    let mut frames: HashSet<u8> = overlays
        .iter()
        .filter(|entry| {
            is_bridge_overlay_index(entry.overlay_id) && !is_high_bridge_index(entry.overlay_id)
        })
        .map(|entry| entry.frame)
        .collect();
    if frames.is_empty() {
        return HashSet::new();
    }
    frames.insert(0);

    let mut keys = HashSet::new();
    for overlay_id in 0u8..=u8::MAX {
        if !is_bridge_overlay_index(overlay_id) || is_high_bridge_index(overlay_id) {
            continue;
        }
        let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id) else {
            continue;
        };
        for &frame in &frames {
            keys.insert(overlay_body_key(
                name.clone(),
                i32::from(frame),
                overlay_registry
                    .flags(overlay_id)
                    .is_some_and(|flags| flags.tiberium),
            ));
        }
    }
    keys
}

fn runtime_tiberium_sprite_keys(
    overlay_registry: &OverlayTypeRegistry,
    tiberium_types: &TiberiumTypeRegistry,
) -> HashSet<OverlaySpriteKey> {
    let mut keys = HashSet::new();
    for ty in tiberium_types.types() {
        let variant_ids = overlay_registry.tiberium_display_variant_ids(ty);
        for (variant, overlay_id) in variant_ids.enumerate() {
            let Some(name) = overlay_registry.name(overlay_id as u8).map(str::to_owned) else {
                continue;
            };
            let ordinary_placement = variant < 12
                && overlay_registry
                    .flags(overlay_id as u8)
                    .is_some_and(|flags| !flags.tiberium);
            for frame in 0..ty.image().density_levels() {
                keys.insert(tiberium_image_key(&name, frame));
                if ordinary_placement {
                    keys.insert(OverlaySpriteKey {
                        name: name.clone(),
                        frame,
                    });
                }
            }
        }
    }
    keys
}

fn runtime_crate_sprite_keys(
    overlay_registry: &OverlayTypeRegistry,
    crate_rules: &CrateRules,
) -> HashSet<OverlaySpriteKey> {
    let selected_ids: HashSet<u8> = [
        crate_rules.wood_crate_img.as_deref(),
        crate_rules.crate_img.as_deref(),
        crate_rules.water_crate_img.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|name| overlay_registry.id_for_name(name))
    .collect();
    let mut keys = HashSet::new();
    for overlay_id in 0u8..=u8::MAX {
        let Some(flags) = overlay_registry.flags(overlay_id) else {
            continue;
        };
        if flags.crate_type
            && crate::map::bridge_facts::high_bridge_stamp_for_overlay(overlay_id).is_none()
            && let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id)
        {
            keys.insert(overlay_body_key(
                name,
                i32::from(CRATE_BODY_FRAME),
                flags.tiberium,
            ));
        }
    }

    for selected_id in selected_ids {
        let Some(flags) = overlay_registry.flags(selected_id) else {
            continue;
        };

        if crate::map::bridge_facts::high_bridge_stamp_for_overlay(selected_id).is_some() {
            continue;
        }
        let mut reachable: Vec<(u8, std::ops::RangeInclusive<u8>)> = Vec::new();
        match selected_id {

            0x7A => {
                reachable.push((0x5C, 0..=2));
                for id in 0x4A..=0x4D {
                    reachable.push((id, 0..=2));
                }
            }
            0x7B => {
                reachable.push((0x5E, 0..=2));
                for id in 0x4A..=0x4D {
                    reachable.push((id, 0..=2));
                }
            }
            0x7C => {
                reachable.push((0x60, 0..=2));
                for id in 0x53..=0x56 {
                    reachable.push((id, 0..=2));
                }
            }
            0x7D => {
                reachable.push((0x62, 0..=2));
                for id in 0x53..=0x56 {
                    reachable.push((id, 0..=2));
                }
            }
            0xE9 => {
                reachable.push((0xDF, 0..=2));
                for id in 0xCD..=0xD0 {
                    reachable.push((id, 0..=2));
                }
            }
            0xEA => {
                reachable.push((0xE1, 0..=2));
                for id in 0xCD..=0xD0 {
                    reachable.push((id, 0..=2));
                }
            }
            0xEB => {
                reachable.push((0xE3, 0..=2));
                for id in 0xD6..=0xD9 {
                    reachable.push((id, 0..=2));
                }
            }
            0xEC => {
                reachable.push((0xE5, 0..=2));
                for id in 0xD6..=0xD9 {
                    reachable.push((id, 0..=2));
                }
            }
            _ if flags.wall => {

            }
            _ if flags.crate_type => {

            }
            _ if flags.land == crate::rules::terrain_rules::LandType::Railroad => {
                reachable.push((selected_id, 0..=0));
            }

            _ if flags.land == crate::rules::terrain_rules::LandType::Tiberium
                && flags.tiberium =>
            {
                reachable.push((selected_id, 0..=11));
            }
            _ => {
                reachable.push((
                    selected_id,
                    native_mark_overlay_data(flags)..=native_mark_overlay_data(flags),
                ));
            }
        }
        for (overlay_id, frames) in reachable {
            let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id) else {
                continue;
            };
            for frame in frames {
                keys.insert(overlay_body_key(
                    name.clone(),
                    i32::from(frame),
                    overlay_registry
                        .flags(overlay_id)
                        .is_some_and(|flags| flags.tiberium),
                ));
            }
        }
    }
    keys
}

#[derive(Debug, Clone, Copy)]
pub struct OverlaySpriteEntry {

    pub uv_origin: [f32; 2],

    pub uv_size: [f32; 2],

    pub pixel_size: [f32; 2],

    pub offset_x: f32,

    pub offset_y: f32,

    pub draw_point_offset: [i32; 2],

    pub extended: bool,
}

pub struct OverlayAtlas {

    pub texture: BatchTexture,

    entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry>,

    art_extent: crate::render::cell_window::ArtExtent,
    zshapes: Option<OverlayZShapes>,

    hd: Option<crate::render::hd_terrain::RgbaTwin>,
}

impl OverlayAtlas {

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
        let indices = &self.texture.source_indices;
        twin.bind(device, queue, &mut self.texture.bind_group, on, |hd| {
            batch.create_picture_hd_binding(device, hd, indices, None)
        });
    }

    pub(crate) fn apply_zshape(
        &self,
        request: OverlayShapeRequest,
        sprite: &OverlaySpriteEntry,
        camera: [f32; 2],
        viewport: [f32; 2],
        instance: &mut crate::render::batch::SpriteInstance,
    ) -> bool {
        self.zshapes.as_ref().is_none_or(|shapes| {
            shapes.apply(
                request,
                sprite.draw_point_offset,
                sprite.extended,
                camera,
                viewport,
                instance,
            )
        })
    }

    pub(crate) fn zshape_bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.zshapes.as_ref().map(|shapes| &shapes.bind_group)
    }

    pub fn get(&self, key: &OverlaySpriteKey) -> Option<&OverlaySpriteEntry> {
        self.entries.get(key)
    }

    pub fn art_extent(&self) -> crate::render::cell_window::ArtExtent {
        self.art_extent
    }

    pub fn terrain_pieces(
        &self,
        name: &str,
        frame: i32,
    ) -> (Option<&OverlaySpriteEntry>, Option<&OverlaySpriteEntry>) {
        (
            self.get(&terrain_body_key(name, frame)),
            self.get(&terrain_shadow_key(name, frame)),
        )
    }

    pub fn sprite_count(&self) -> usize {
        self.entries.len()
    }
}

struct RenderedOverlay {
    key: OverlaySpriteKey,
    rgba: Vec<u8>,
    source_indices: Vec<u8>,
    width: u32,
    height: u32,
    offset_x: f32,
    offset_y: f32,
    draw_point_offset: [i32; 2],
    extended: bool,
}

#[cfg_attr(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    allow(private_interfaces)
)]
pub fn build_overlay_atlas(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    overlays: &[OverlayEntry],
    terrain_objects: &[TerrainObject],
    extra_terrain_types: &[String],
    asset_manager: &AssetManager,
    theater_palette: &Palette,
    unit_palette: &Palette,
    tiberium_palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    rules: &RuleSet,
    smudge_types: Option<&crate::rules::smudge_type::SmudgeTypeRegistry>,
    rubble_arts: &[crate::rules::building_rubble::RubbleArt],
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    rubble_shadows: &mut Vec<Option<crate::render::picture_atlas::StoredPictureFrame>>,
) -> Option<OverlayAtlas> {
    build_overlay_atlas_on_device(
        &gpu.device,
        &gpu.queue,
        batch,
        overlays,
        terrain_objects,
        extra_terrain_types,
        asset_manager,
        theater_palette,
        unit_palette,
        tiberium_palette,
        theater_ext,
        theater_name,
        overlay_registry,
        rules,
        smudge_types,
        rubble_arts,
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        rubble_shadows,
    )
}

pub(crate) fn build_overlay_atlas_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    overlays: &[OverlayEntry],
    terrain_objects: &[TerrainObject],
    extra_terrain_types: &[String],
    asset_manager: &AssetManager,
    theater_palette: &Palette,
    unit_palette: &Palette,
    tiberium_palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    rules: &RuleSet,
    smudge_types: Option<&crate::rules::smudge_type::SmudgeTypeRegistry>,
    rubble_arts: &[crate::rules::building_rubble::RubbleArt],
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    rubble_shadows: &mut Vec<Option<crate::render::picture_atlas::StoredPictureFrame>>,
) -> Option<OverlayAtlas> {
    let tiberium_types = &rules.tiberium_types;
    let crate_rules = &rules.crate_rules;

    let mut needed: HashSet<OverlaySpriteKey> = HashSet::new();

    for entry in overlays {
        if let Some(mapped_name) =
            resolve_overlay_name_for_render(overlay_registry, entry.overlay_id)
        {
            let tiberium = overlay_registry
                .flags(entry.overlay_id)
                .is_some_and(|flags| flags.tiberium);
            needed.insert(overlay_body_key(
                mapped_name.clone(),
                i32::from(entry.frame),
                tiberium,
            ));

            needed.insert(overlay_body_key(mapped_name, 0, tiberium));
        }
    }

    let low_bridge_keys = runtime_low_bridge_sprite_keys(overlays, overlay_registry);
    if !low_bridge_keys.is_empty() {
        log::info!(
            "Pre-loading {} live low-bridge overlay variant(s)",
            low_bridge_keys.len()
        );
        needed.extend(low_bridge_keys);
    }

    let tiberium_keys = runtime_tiberium_sprite_keys(overlay_registry, tiberium_types);
    if !tiberium_keys.is_empty() {
        log::info!(
            "Pre-loading {} tiberium display frame(s)",
            tiberium_keys.len()
        );
        needed.extend(tiberium_keys);
    }

    let mut wall_names_loaded: HashSet<String> = HashSet::new();
    let mut wall_frames_loaded: u32 = 0;
    for overlay_id in 0u8..=u8::MAX {
        let Some(flags) = overlay_registry.flags(overlay_id) else {
            continue;
        };
        if !flags.wall {
            continue;
        }
        let Some(mapped_name) = resolve_overlay_name_for_render(overlay_registry, overlay_id)
        else {
            continue;
        };
        if wall_names_loaded.insert(mapped_name.clone()) {
            let frame_count: u32 = wall_body_frame_count(flags.damage_levels);
            wall_frames_loaded += frame_count;
            for frame in 0..frame_count {
                needed.insert(overlay_body_key(
                    mapped_name.clone(),
                    frame as i32,
                    flags.tiberium,
                ));
            }
        }
    }
    let crate_keys = runtime_crate_sprite_keys(overlay_registry, crate_rules);
    let crate_names_loaded: HashSet<String> =
        crate_keys.iter().map(|key| key.name.clone()).collect();
    needed.extend(crate_keys);
    if !wall_names_loaded.is_empty() {
        log::info!(
            "Pre-loaded {} damage/connectivity frames for {} wall type(s): {:?}",
            wall_frames_loaded,
            wall_names_loaded.len(),
            wall_names_loaded,
        );
    }
    if !crate_names_loaded.is_empty() {
        log::info!(
            "Pre-loaded crate overlay body frame for {:?}",
            crate_names_loaded,
        );
    }

    let mut terrain_names: Vec<&str> = Vec::new();
    for name in terrain_objects
        .iter()
        .map(|object| object.name.as_str())
        .chain(extra_terrain_types.iter().map(String::as_str))
    {
        if !terrain_names.contains(&name) {
            terrain_names.push(name);
        }
    }

    if needed.is_empty() && terrain_names.is_empty() {
        log::info!("No overlay/terrain sprites needed — skipping overlay atlas");
        return None;
    }

    log::info!(
        "Building overlay atlas for {} unique (name, frame) pairs",
        needed.len()
    );

    let mut rendered: Vec<RenderedOverlay> = Vec::with_capacity(needed.len());
    let mut load_fail_count: u32 = 0;
    let art = rules.art();
    let any_picture = art.declares_any_picture();
    let mut pictures = crate::render::picture_atlas::PictureSources::default();

    for key in &needed {
        let resource_image = key.name.strip_prefix(TIBERIUM_IMAGE_PREFIX);

        if let Some((section, decl)) = any_picture
            .then(|| overlay_registry.declared_picture(resource_image.unwrap_or(&key.name), art))
            .flatten()
        {
            let y_offset = overlay_registry
                .flags_by_name(resource_image.unwrap_or(&key.name))
                .map_or(0.0, |flags| {
                    let mut flags = flags.clone();
                    flags.tiberium |= resource_image.is_some();
                    flags.y_draw_offset()
                });
            let source = crate::render::picture_atlas::PictureSource {
                section: section.to_owned(),
                decl: decl.clone(),
            };
            match usize::try_from(key.frame).ok().and_then(|frame| {
                let frames = pictures.frames(&source, art, asset_manager, theater_name)?;
                render_picture_frame(frames, key.clone(), frame, y_offset)
            }) {
                Some(sprite) => rendered.push(sprite),
                None => load_fail_count += 1,
            }
            continue;
        }
        let mut flags: OverlayTypeFlags = overlay_registry
            .flags_by_name(resource_image.unwrap_or(&key.name))
            .cloned()
            .unwrap_or_default();
        if resource_image.is_some() {

            flags.tiberium = true;
        }

        let palette: &Palette = if flags.tiberium {
            tiberium_palette
        } else if flags.wall || flags.is_veins || flags.is_veinhole_monster {
            unit_palette
        } else {
            theater_palette
        };
        match render_overlay_sprite(
            asset_manager,
            palette,
            key,
            theater_ext,
            theater_name,
            overlay_registry,
            &flags,
        ) {
            Some(sprite) => rendered.push(sprite),
            None => {
                load_fail_count += 1;

                let candidates =
                    overlay_registry.shp_candidates(&key.name, theater_ext, theater_name);
                log::debug!(
                    "Overlay sprite not found: name={} frame={} (tried: {:?})",
                    key.name,
                    key.frame,
                    candidates,
                );
            }
        }
    }

    log::info!(
        "Overlay sprites: {} rendered, {} failed to load (of {} needed)",
        rendered.len(),
        load_fail_count,
        needed.len()
    );

    let overlay_sprite_count = rendered.len();
    for &name in &terrain_names {
        let Some(terrain_type) = rules.terrain_object_type_case_insensitive(name) else {
            continue;
        };
        if let Some((section, decl)) = any_picture
            .then(|| terrain_type.declared_picture(art))
            .flatten()
        {
            let source = crate::render::picture_atlas::PictureSource {
                section: section.to_owned(),
                decl: decl.clone(),
            };
            if let Some(frames) = pictures.frames(&source, art, asset_manager, theater_name) {
                rendered.extend(render_terrain_picture(frames, terrain_type));
            }
            continue;
        }
        let Some(shape_filename) = rules.terrain_shape_filename(name) else {
            continue;
        };
        let palette = if terrain_type.spawns_tiberium {
            unit_palette
        } else {
            theater_palette
        };
        rendered.extend(render_terrain_sprites(
            asset_manager,
            palette,
            terrain_type,
            shape_filename,
        ));
    }
    log::info!(
        "Terrain sprites: {} for {} type(s)",
        rendered.len() - overlay_sprite_count,
        terrain_names.len()
    );

    let mut smudge_rendered_count: u32 = 0;
    let mut smudge_failed_count: u32 = 0;
    if let Some(smudge_reg) = smudge_types {
        for (_id, def) in smudge_reg.iter_with_id() {
            let file_basename: &str = def.image_name.as_deref().unwrap_or(&def.name);
            if let Some((section, decl)) = any_picture
                .then(|| {
                    art.resolve_declared_picture(&def.name, def.image_name.as_deref().unwrap_or(""))
                })
                .flatten()
            {
                let source = crate::render::picture_atlas::PictureSource {
                    section: section.to_owned(),
                    decl: decl.clone(),
                };
                match pictures
                    .frames(&source, art, asset_manager, theater_name)
                    .and_then(|frames| render_smudge_picture(frames, &def.name))
                {
                    Some(sprite) => {
                        rendered.push(sprite);
                        smudge_rendered_count += 1;
                    }
                    None => smudge_failed_count += 1,
                }
                continue;
            }
            match render_smudge_sprite(
                asset_manager,
                theater_palette,
                &def.name,
                file_basename,
                theater_ext,
            ) {
                Some(sprite) => {
                    rendered.push(sprite);
                    smudge_rendered_count += 1;
                }
                None => {
                    smudge_failed_count += 1;
                    let candidates: Vec<String> = smudge_shp_candidates(file_basename, theater_ext);
                    log::debug!(
                        "Smudge sprite not found: name={} (tried: {:?})",
                        def.name,
                        candidates,
                    );
                }
            }
        }
        log::info!(
            "Smudge sprites: {} rendered, {} failed (of {} types)",
            smudge_rendered_count,
            smudge_failed_count,
            smudge_reg.len(),
        );
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    drop(pictures);

    let mut rubble_loaded: HashSet<OverlaySpriteKey> = HashSet::new();

    let mut rubble_pictures =
        crate::render::picture_atlas::rubble_pictures(rubble_arts, asset_manager).into_iter();
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let mut shadow_keys = HashSet::with_capacity(rubble_arts.len());
    for art in rubble_arts {
        let picture = rubble_pictures.next().flatten();

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        rubble_shadows.push(
            picture
                .as_ref()
                .filter(|_| shadow_keys.insert((art.shp.as_str(), art.shadow_frame)))
                .and_then(|frames| frames.stored_frame(usize::from(art.shadow_frame)))
                .map(|mut frame| {
                    frame.sprite.rgba = Vec::new();
                    frame
                }),
        );
        let key = rubble_key(&art.shp, art.body_frame);
        if rubble_loaded.contains(&key) {
            continue;
        }

        if art.picture.is_some() {
            if let Some(sprite) = picture.and_then(|frames| render_rubble_picture(&frames, art)) {
                rendered.push(sprite);
                rubble_loaded.insert(key);
            }
            continue;
        }
        let Some(shp) = asset_manager
            .get_ref(&art.shp)
            .and_then(|data| ShpFile::from_bytes(data).ok())
        else {
            continue;
        };
        let Some(sprite) = render_decoded_overlay_frame(
            &shp,
            theater_palette,
            key.clone(),
            usize::from(art.body_frame),
            0.0,
        )
        .filter(|sprite| sprite.width > 0 && sprite.height > 0) else {
            continue;
        };
        rendered.push(sprite);
        rubble_loaded.insert(key);
    }
    if !rubble_loaded.is_empty() {
        log::info!("Rubble sprites: {} rendered", rubble_loaded.len());
    }

    if rendered.is_empty() {
        return None;
    }

    if std::env::var_os("JIMAO_HD_DUMP_TERRAIN").is_some() {
        let mut every: Vec<RenderedOverlay> = Vec::new();
        for overlay_id in 0u8..=u8::MAX {
            let Some(flags) = overlay_registry.flags(overlay_id).cloned() else {
                continue;
            };
            let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id) else {
                continue;
            };
            let palette: &Palette = if flags.tiberium {
                tiberium_palette
            } else if flags.wall || flags.is_veins || flags.is_veinhole_monster {
                unit_palette
            } else {
                theater_palette
            };
            for frame in 0..64 {
                let key = overlay_body_key(name.clone(), frame, flags.tiberium);
                every.extend(render_overlay_sprite(
                    asset_manager,
                    palette,
                    &key,
                    theater_ext,
                    theater_name,
                    overlay_registry,
                    &flags,
                ));
            }
        }
        let mut names: Vec<&String> = rules.terrain_object_types.keys().collect();
        names.sort();
        for name in names {
            let (Some(terrain_type), Some(shape)) = (
                rules.terrain_object_type_case_insensitive(name),
                rules.terrain_shape_filename(name),
            ) else {
                continue;
            };
            let palette = if terrain_type.spawns_tiberium {
                unit_palette
            } else {
                theater_palette
            };
            every.extend(render_terrain_sprites(
                asset_manager,
                palette,
                terrain_type,
                shape,
            ));
        }
        crate::render::hd_terrain::dump_rgba(
            every
                .iter()
                .chain(&rendered)
                .filter(|sprite| !sprite.key.name.starts_with("__terrain_shadow::"))
                .map(|sprite| (sprite.width, sprite.height, sprite.rgba.as_slice())),
            "srgba",
        );
    }

    let mut atlas = pack_overlay_sprites(device, queue, batch, &rendered);
    atlas.zshapes = OverlayZShapes::load(device, queue, batch, asset_manager, theater_ext);
    Some(atlas)
}

fn render_overlay_sprite(
    asset_manager: &AssetManager,
    palette: &Palette,
    key: &OverlaySpriteKey,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    flags: &OverlayTypeFlags,
) -> Option<RenderedOverlay> {

    let forced_shape = flags
        .tiberium
        .then(forced_tiberium_image_name)
        .flatten()
        .and_then(|forced_name| {
            [
                format!("{}.{}", forced_name.to_ascii_lowercase(), theater_ext),
                format!("{}.shp", forced_name.to_ascii_lowercase()),
                format!("{}.{}", forced_name, theater_ext),
                format!("{}.shp", forced_name),
            ]
            .into_iter()
            .find_map(|name| {
                ShpFile::from_bytes(asset_manager.get_ref(&name)?)
                    .ok()
                    .map(|shp| (name, shp))
            })
        });

    let (found_name, shp) = forced_shape.or_else(|| {
        load_overlay_shape(
            asset_manager,
            overlay_registry,
            key.name
                .strip_prefix(TIBERIUM_IMAGE_PREFIX)
                .unwrap_or(&key.name),
            theater_ext,
            theater_name,
        )
    })?;
    log::trace!("Overlay sprite {} uses {}", key.name, found_name);

    let frame_sizes: Vec<(u16, u16)> = shp
        .frames
        .iter()
        .map(|fr| (fr.frame_width, fr.frame_height))
        .collect();
    let frame_idx: usize = resolve_body_frame(u8::try_from(key.frame).ok()?, &frame_sizes)?;
    render_decoded_overlay_frame(&shp, palette, key.clone(), frame_idx, flags.y_draw_offset())
}

fn render_terrain_sprites(
    asset_manager: &AssetManager,
    palette: &Palette,
    terrain_type: &TerrainObjectType,
    shape_filename: &str,
) -> Vec<RenderedOverlay> {
    let Some(shp) = asset_manager
        .get_ref(shape_filename)
        .and_then(|bytes| ShpFile::from_bytes(bytes).ok())
    else {
        log::debug!("Terrain image not found: {shape_filename}");
        return Vec::new();
    };
    let name = &terrain_type.name;
    let half = shp.frames.len() / 2;
    let frames = if terrain_type.is_animated {
        0..half.max(1)
    } else {
        0..2
    };
    let mut sprites = Vec::with_capacity(frames.len());
    for frame in frames {

        let stage = frame as i32;
        for (key, index) in [
            (terrain_body_key(name, stage), frame),
            (terrain_shadow_key(name, stage), frame + half),
        ] {
            if shp
                .frames
                .get(index)
                .is_some_and(|source| source.frame_width > 0 && source.frame_height > 0)
            {
                sprites.extend(render_decoded_overlay_frame(&shp, palette, key, index, 0.0));
            }
        }
    }
    sprites
}

fn render_decoded_overlay_frame(
    shp: &ShpFile,
    palette: &Palette,
    key: OverlaySpriteKey,
    frame_idx: usize,
    y_offset: f32,
) -> Option<RenderedOverlay> {
    let frame = shp.frames.get(frame_idx)?;
    let (offset_x, offset_y) = stored_frame_offset(
        shp.width,
        shp.height,
        frame.frame_x,
        frame.frame_y,
        y_offset,
    );
    Some(RenderedOverlay {
        key,
        rgba: shp.frame_to_rgba(frame_idx, palette).ok()?,
        source_indices: frame.pixels.clone(),
        width: u32::from(frame.frame_width),
        height: u32::from(frame.frame_height),
        offset_x,
        offset_y,
        draw_point_offset: [
            i32::from(shp.width / 2) - i32::from(frame.frame_x),
            i32::from(shp.height / 2) - i32::from(frame.frame_y),
        ],
        extended: frame.format & 2 != 0,
    })
}

fn render_rubble_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    art: &crate::rules::building_rubble::RubbleArt,
) -> Option<RenderedOverlay> {
    render_picture_frame(
        frames,
        rubble_key(&art.shp, art.body_frame),
        usize::from(art.body_frame),
        0.0,
    )
}

fn render_picture_frame(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    key: OverlaySpriteKey,
    frame: usize,
    y_offset: f32,
) -> Option<RenderedOverlay> {
    let frame = frames.stored_frame(frame)?;
    Some(RenderedOverlay {
        key,
        width: frame.sprite.size[0],
        height: frame.sprite.size[1],
        rgba: frame.sprite.rgba,
        source_indices: frame.sprite.indices,
        offset_x: frame.offset[0],
        offset_y: frame.offset[1] + y_offset,
        draw_point_offset: frame.draw_point,
        extended: false,
    })
}

fn render_terrain_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    terrain_type: &TerrainObjectType,
) -> Vec<RenderedOverlay> {
    let half = frames.frame_count() / 2;
    let stages = if terrain_type.is_animated {
        0..half.max(1)
    } else {
        0..2
    };
    let name = &terrain_type.name;
    let mut sprites = Vec::with_capacity(stages.len());
    for frame in stages {
        let stage = frame as i32;
        sprites.extend(render_picture_frame(
            frames,
            terrain_body_key(name, stage),
            frame,
            0.0,
        ));
        sprites.extend(render_picture_frame(
            frames,
            terrain_shadow_key(name, stage),
            frame + half,
            0.0,
        ));
    }
    sprites
}

fn render_smudge_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    name: &str,
) -> Option<RenderedOverlay> {
    let sprite = frames.sprite(0, crate::render::picture_atlas::HouseColor::Own)?;
    let [full_w, full_h] = frames.canvas;
    let mut rgba = vec![0u8; (full_w * full_h * 4) as usize];
    let mut indices = vec![0u8; (full_w * full_h) as usize];
    for y in 0..sprite.size[1] {
        let source = (y * sprite.size[0]) as usize;
        let destination = ((sprite.origin[1] + y) * full_w + sprite.origin[0]) as usize;
        let width = sprite.size[0] as usize;
        rgba[destination * 4..(destination + width) * 4]
            .copy_from_slice(&sprite.rgba[source * 4..(source + width) * 4]);
        indices[destination..destination + width]
            .copy_from_slice(&sprite.indices[source..source + width]);
    }
    Some(RenderedOverlay {
        key: smudge_key(name),
        rgba,
        source_indices: indices,
        width: full_w,
        height: full_h,
        offset_x: -(full_w as f32) / 2.0,
        offset_y: -(full_h as f32) / 2.0,
        draw_point_offset: [0; 2],
        extended: false,
    })
}

pub(crate) fn stored_frame_offset(
    canvas_width: u16,
    canvas_height: u16,
    frame_x: u16,
    frame_y: u16,
    y_offset: f32,
) -> (f32, f32) {
    (
        f32::from(frame_x) - f32::from(canvas_width / 2),
        f32::from(frame_y) - f32::from(canvas_height / 2) + y_offset,
    )
}

fn smudge_shp_candidates(name: &str, theater_ext: &str) -> Vec<String> {
    let upper = name.to_string();
    let lower = name.to_ascii_lowercase();
    vec![
        format!("{}.{}", lower, theater_ext),
        format!("{}.shp", lower),
        format!("{}.{}", upper, theater_ext),
        format!("{}.shp", upper),
    ]
}

fn forced_tiberium_image_name() -> Option<&'static str> {

    static FORCED: OnceLock<Option<String>> = OnceLock::new();
    FORCED
        .get_or_init(|| {
            std::env::var("RA2_FORCE_TIB_IMAGE")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
        .as_deref()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverlayRadarColorSource {

    Cell,

    OverlayType,
}

pub fn compute_overlay_radar_colors(
    asset_manager: &AssetManager,
    overlay_registry: &OverlayTypeRegistry,
    source: OverlayRadarColorSource,
    overlay_names: &BTreeMap<u8, String>,
    theater_ext: &str,
    theater_name: &str,
    art_registry: &ArtRegistry,
) -> HashMap<(u8, u8), [u8; 3]> {

    let mut shp_cache: HashMap<u8, ShpFile> = HashMap::new();
    let mut result: HashMap<(u8, u8), [u8; 3]> = HashMap::new();

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let picture_colors = |section: &str, decl: &art_data::PictureDecl| {
        art_registry
            .find_picture(section, decl, theater_name, |file| {
                asset_manager.get_ref(file)
            })
            .and_then(|(_, bytes)| {

                let mut stream = crate::assets::picture_file::FrameStream::new(bytes).ok()?;
                let mut colors = Vec::new();
                for frame in 0..=u8::MAX {
                    let Some(Ok(rgba)) = stream.next_frame() else {
                        break;
                    };
                    if let Some(rgb) = crate::assets::picture_file::mean_color(rgba) {
                        colors.push((frame, rgb));
                    }
                }
                Some(colors)
            })
    };

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let picture_colors = |section: &str, decl: &art_data::PictureDecl| {
        art_registry
            .find_picture(section, decl, theater_name, |file| {
                asset_manager.get_shared(file)
            })
            .and_then(|(_, bytes)| {

                let mut stream = crate::assets::picture_file::FrameStream::new(&bytes).ok()?;
                let mut colors = Vec::new();
                for frame in 0..=u8::MAX {
                    let Some(Ok(rgba)) = stream.next_frame() else {
                        break;
                    };
                    if let Some(rgb) = crate::assets::picture_file::mean_color(rgba) {
                        colors.push((frame, rgb));
                    }
                }
                Some(colors)
            })
    };
    for (&overlay_id, name) in overlay_names {
        let cell_anim_source = source == OverlayRadarColorSource::Cell
            && overlay_registry
                .flags(overlay_id)
                .is_some_and(|flags| flags.tiberium);
        let declared = if cell_anim_source {
            overlay_registry
                .flags(overlay_id)
                .and_then(|flags| flags.cell_anim.as_deref())

                .and_then(|anim| art_registry.resolve_declared_picture(anim, ""))
        } else {
            overlay_registry.declared_picture(name, art_registry)
        };
        if let Some((section, decl)) = declared {
            for (frame, rgb) in picture_colors(section, decl).unwrap_or_default() {
                result.insert((overlay_id, frame), rgb);
            }
            continue;
        }
        let load = |candidates: Vec<String>| {
            candidates.iter().find_map(|candidate| {
                asset_manager
                    .get_ref(candidate)
                    .and_then(|data| ShpFile::from_bytes(data).ok())
            })
        };
        let flags = overlay_registry.flags(overlay_id);
        let is_tiberium = flags.is_some_and(|flags| flags.tiberium);
        let cell_anim = || {
            flags
                .and_then(|flags| flags.cell_anim.as_deref())
                .and_then(|anim| {
                    let image_id = art_registry.resolve_anim_image_id(anim);
                    load(art_data::effect_shp_candidates(
                        crate::rules::art_data::EffectImageKind::Animation,
                        Some(art_registry),
                        anim,
                        &image_id,
                        theater_ext,
                        theater_name,
                    ))
                })
        };
        let shp = if source == OverlayRadarColorSource::Cell && is_tiberium {
            cell_anim()
        } else {
            load_overlay_shape(
                asset_manager,
                overlay_registry,
                name,
                theater_ext,
                theater_name,
            )
            .map(|(_, shp)| shp)
            .or_else(cell_anim)
        };
        if let Some(shp) = shp {
            shp_cache.insert(overlay_id, shp);
        }
    }

    for (&overlay_id, shp) in &shp_cache {
        for (frame, header) in shp.frames.iter().take(usize::from(u8::MAX) + 1).enumerate() {
            if let Ok(frame) = u8::try_from(frame) {

                let rgb = if source == OverlayRadarColorSource::Cell
                    && overlay_registry
                        .flags(overlay_id)
                        .is_some_and(|flags| flags.tiberium)
                {
                    header.radar_color
                } else {
                    crate::rules::overlay_types::overlay_radar_channel_order(
                        overlay_id,
                        header.radar_color,
                    )
                };
                result.insert((overlay_id, frame), rgb);
            }
        }
    }

    log::info!(
        "Loaded overlay SHP-header radar colors: {} entries from {} overlay IDs",
        result.len(),
        overlay_names.len(),
    );

    result
}

fn render_smudge_sprite(
    asset_manager: &AssetManager,
    palette: &Palette,
    key_name: &str,
    file_basename: &str,
    theater_ext: &str,
) -> Option<RenderedOverlay> {
    let candidates: Vec<String> = smudge_shp_candidates(file_basename, theater_ext);

    let mut found_name: String = String::new();
    let mut shp_opt: Option<ShpFile> = None;
    for candidate in &candidates {
        let Some(data) = asset_manager.get_ref(candidate) else {
            continue;
        };
        let Ok(shp) = ShpFile::from_bytes(data) else {
            continue;
        };
        let has_drawable = shp
            .frames
            .iter()
            .any(|fr| fr.frame_width > 0 && fr.frame_height > 0);
        if !has_drawable {
            continue;
        }
        found_name = candidate.clone();
        shp_opt = Some(shp);
        break;
    }
    let shp: ShpFile = shp_opt?;
    log::trace!("Smudge sprite {} uses {}", key_name, found_name);

    if shp.frames.is_empty() {
        return None;
    }
    let frame = &shp.frames[0];
    if frame.frame_width == 0 || frame.frame_height == 0 {
        return None;
    }

    let frame_rgba: Vec<u8> = match shp.frame_to_rgba(0, palette) {
        Ok(rgba) => rgba,
        Err(_) => return None,
    };

    let full_w: u32 = shp.width as u32;
    let full_h: u32 = shp.height as u32;
    let mut full_rgba: Vec<u8> = vec![0u8; (full_w * full_h * 4) as usize];
    let mut full_indices = vec![0u8; (full_w * full_h) as usize];

    let fw: u32 = frame.frame_width as u32;
    let fh: u32 = frame.frame_height as u32;
    let fx: u32 = frame.frame_x as u32;
    let fy: u32 = frame.frame_y as u32;

    for y in 0..fh {
        let dst_y: u32 = fy + y;
        if dst_y >= full_h {
            break;
        }
        let src_off: usize = (y * fw * 4) as usize;
        let copy_w: u32 = fw.min(full_w.saturating_sub(fx));
        let dst_off: usize = ((dst_y * full_w + fx) * 4) as usize;
        let bytes: usize = (copy_w * 4) as usize;
        if src_off + bytes <= frame_rgba.len() && dst_off + bytes <= full_rgba.len() {
            full_rgba[dst_off..dst_off + bytes]
                .copy_from_slice(&frame_rgba[src_off..src_off + bytes]);
            let source = (y * fw) as usize;
            let destination = (dst_y * full_w + fx) as usize;
            full_indices[destination..destination + copy_w as usize]
                .copy_from_slice(&frame.pixels[source..source + copy_w as usize]);
        }
    }

    let offset_x: f32 = -(full_w as f32) / 2.0;
    let offset_y: f32 = -(full_h as f32) / 2.0;

    Some(RenderedOverlay {
        key: smudge_key(key_name),
        rgba: full_rgba,
        source_indices: full_indices,
        width: full_w,
        height: full_h,
        offset_x,
        offset_y,
        draw_point_offset: [0; 2],
        extended: false,
    })
}

#[cfg(all(test, tests_render_a_r))]
#[path = "overlay_atlas_tibtre_tests.rs"]
mod tibtre_tests;

#[cfg(all(test, tests_render_a_r))]
#[path = "overlay_atlas_mirage_tests.rs"]
mod mirage_tests;

fn pack_overlay_sprites(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: &[RenderedOverlay],
) -> OverlayAtlas {
    let PackedOverlaySprites {
        rgba,
        source_indices,
        entries,
        pictures,
        width: atlas_width,
        height: atlas_height,
    } = pack_overlay_pixels(sprites, device.limits().max_texture_dimension_2d);
    log::info!(
        "Overlay atlas: {}x{} px ({:.1} MB), {} sprites",
        atlas_width,
        atlas_height,
        (atlas_width as u64 * atlas_height as u64 * 5) as f64 / (1024.0 * 1024.0),
        entries.len()
    );

    let texture: BatchTexture = batch.create_texture_on_device(
        device,
        queue,
        &rgba,
        atlas_width,
        atlas_height,
        Some(&source_indices),
    );

    let hd = crate::render::hd_art::pack_available()
        .then(|| {
            crate::render::hd_terrain::RgbaTwin::new(
                "overlay atlas",
                rgba,
                [atlas_width, atlas_height],
                pictures,
                [255, 0, 255],
            )
        })
        .flatten();
    OverlayAtlas {
        texture,
        art_extent: crate::render::cell_window::ArtExtent::of(entries.values()),
        entries,
        zshapes: None,
        hd,
    }
}

struct PackedOverlaySprites {
    rgba: Vec<u8>,
    source_indices: Vec<u8>,
    entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry>,

    pictures: Vec<([u32; 2], [u32; 2])>,
    width: u32,
    height: u32,
}

fn pack_overlay_pixels(sprites: &[RenderedOverlay], max_texture_dim: u32) -> PackedOverlaySprites {
    let sizes: Vec<[u32; 2]> = sprites
        .iter()
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    let plan = atlas_growth::plan_initial_shelves(
        &sizes,
        atlas_growth::InitialShelfPolicy {
            padding: atlas_growth::SPRITE_PADDING,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let atlas_width = plan.width;
    let used_height = plan.single_page_height();
    if used_height > max_texture_dim {
        log::warn!(
            "Overlay atlas height {} exceeds GPU limit {} at max width",
            used_height,
            max_texture_dim
        );
    }

    let atlas_height = used_height.min(max_texture_dim).max(1);
    let atlas_width = atlas_width.max(1);
    let mut left_out = 0usize;

    let mut rgba: Vec<u8> = vec![0u8; (atlas_width * atlas_height * 4) as usize];
    let mut source_indices = vec![0u8; (atlas_width * atlas_height) as usize];
    let mut entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry> =
        LookupMap::with_capacity_and_hasher(plan.placements.len(), Default::default());
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let mut pictures = Vec::with_capacity(plan.placements.len());

    for placed in &plan.placements {
        let [px, py] = placed.origin;
        let spr: &RenderedOverlay = &sprites[placed.index];
        let w: u32 = spr.width;
        let h: u32 = spr.height;
        if py.saturating_add(h) > atlas_height || px.saturating_add(w) > atlas_width {
            left_out += 1;
            continue;
        }
        if spr.rgba.len() == (w * h * 4) as usize {
            pictures.push(([px, py], [w, h]));
        }

        for y in 0..h {
            let src_start: usize = (y * w * 4) as usize;
            let src_end: usize = src_start + (w * 4) as usize;
            let dst_start: usize = (((py + y) * atlas_width + px) * 4) as usize;
            let dst_end: usize = dst_start + (w * 4) as usize;
            if src_end <= spr.rgba.len() && dst_end <= rgba.len() {
                rgba[dst_start..dst_end].copy_from_slice(&spr.rgba[src_start..src_end]);
                source_indices[dst_start / 4..dst_end / 4]
                    .copy_from_slice(&spr.source_indices[src_start / 4..src_end / 4]);
            }
        }

        entries.insert(
            spr.key.clone(),
            OverlaySpriteEntry {
                uv_origin: [px as f32 / aw, py as f32 / ah],
                uv_size: [w as f32 / aw, h as f32 / ah],
                pixel_size: [w as f32, h as f32],
                offset_x: spr.offset_x,
                offset_y: spr.offset_y,
                draw_point_offset: spr.draw_point_offset,
                extended: spr.extended,
            },
        );
    }

    if left_out > 0 {
        log::error!(
            "Overlay atlas: {left_out} sprites past the {atlas_width}x{atlas_height} px page this GPU allows are left out"
        );
    }
    PackedOverlaySprites {
        rgba,
        source_indices,
        entries,
        pictures,
        width: atlas_width,
        height: atlas_height,
    }
}

#[cfg(test)]
impl OverlayAtlas {
    pub(crate) fn from_test_texture(texture: BatchTexture) -> Self {
        Self {
            texture,
            entries: LookupMap::default(),
            art_extent: Default::default(),
            zshapes: None,
            hd: None,
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    #[test]
    fn animated_terrain_binds_stage_256_body_and_paired_shadow() {
        use super::*;

        let directory = crate::map::source::test_support::TestDirectory::new("terrain-stage-256");
        let mut bytes = vec![0u8; 8 + 514 * 24];
        for (offset, value) in [(2, 1u16), (4, 1), (6, 514)] {
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }

        for (frame, index) in [(256, 7u8), (513, 1)] {
            let header = 8 + frame * 24;
            bytes[header + 4..header + 6].copy_from_slice(&1u16.to_le_bytes());
            bytes[header + 6..header + 8].copy_from_slice(&1u16.to_le_bytes());
            let offset = bytes.len() as u32;
            bytes[header + 20..header + 24].copy_from_slice(&offset.to_le_bytes());
            bytes.push(index);
        }
        directory.write("TIBTRE01.TEM", &bytes);
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let palette = Palette::from_bytes(&[0; 768]).unwrap();
        let ini = IniFile::from_str(
            "[TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nIsAnimated=yes\nSpawnsTiberium=yes\n",
        );
        let art = IniFile::from_str("[TIBTRE01]\nTheater=yes\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.bind_terrain_assets(&assets, "TEM", TerrainAssetLoadPhase::Fresh);
        let sprites = render_terrain_sprites(
            &assets,
            &palette,
            rules
                .terrain_object_type_case_insensitive("TIBTRE01")
                .unwrap(),
            rules.terrain_shape_filename("TIBTRE01").unwrap(),
        );
        assert_eq!(sprites.len(), 2, "both pieces of the last pre-reset stage");
        let packed = pack_overlay_pixels(&sprites, 64);
        for (prefix, index) in [("__terrain::", 7), ("__terrain_shadow::", 1)] {
            let (key, entry) = packed
                .entries
                .iter()
                .find(|(key, _)| key.name.starts_with(prefix))
                .unwrap();
            assert_eq!(key.frame, 256);
            let x = (entry.uv_origin[0] * packed.width as f32).round() as usize;
            let y = (entry.uv_origin[1] * packed.height as f32).round() as usize;
            assert_eq!(packed.source_indices[y * packed.width as usize + x], index);
        }
    }

    #[test]
    fn static_extended_pair_preserves_source_indices_through_decode_and_atlas_copy() {
        use super::*;

        let mut bytes = vec![0u8; 56];
        for (offset, value) in [(2, 155u16), (4, 155), (6, 2)] {
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        for (frame, x, y, payload) in [
            (0usize, 61u16, 1u16, vec![1u8, 0, 1, 240, 255]),
            (1, 79, 43, vec![0, 1, 1, 0, 1, 254]),
        ] {
            let h = 8 + frame * 24;
            for (off, value) in [(0, x), (2, y), (4, 4), (6, 1)] {
                bytes[h + off..h + off + 2].copy_from_slice(&value.to_le_bytes());
            }
            bytes[h + 8] = 3;
            let offset = bytes.len() as u32;
            bytes[h + 20..h + 24].copy_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&((payload.len() + 2) as u16).to_le_bytes());
            bytes.extend_from_slice(&payload);
        }
        let shp = ShpFile::from_bytes(&bytes).unwrap();
        let palette = Palette::from_bytes(&[0u8; 768]).unwrap();
        let key = terrain_body_key("TREE01", 0);
        let body = render_decoded_overlay_frame(&shp, &palette, key.clone(), 0, 0.0).unwrap();
        let shadow_key = terrain_shadow_key("TREE01", 0);
        let shadow =
            render_decoded_overlay_frame(&shp, &palette, shadow_key.clone(), 1, 0.0).unwrap();
        assert_eq!((body.offset_x, body.offset_y), (-16.0, -76.0));
        assert_eq!((shadow.offset_x, shadow.offset_y), (2.0, -34.0));
        assert_eq!(body.source_indices, [1, 0, 240, 255]);
        assert_eq!(shadow.source_indices, [0, 1, 0, 254]);
        assert_eq!(body.rgba[..8], [0, 0, 0, 255, 0, 0, 0, 0]);
        let packed = pack_overlay_pixels(&[body, shadow], 64);
        for (key, expected) in [(key, [1u8, 0, 240, 255]), (shadow_key, [0, 1, 0, 254])] {
            let entry = &packed.entries[&key];
            let x = (entry.uv_origin[0] * packed.width as f32).round() as usize;
            let y = (entry.uv_origin[1] * packed.height as f32).round() as usize;
            let start = y * packed.width as usize + x;
            assert_eq!(packed.source_indices[start..start + 4], expected);
            for (j, index) in expected.into_iter().enumerate() {
                assert_eq!(
                    packed.rgba[(start + j) * 4 + 3],
                    if index == 0 { 0 } else { 255 }
                );
            }
            assert_eq!(
                packed.source_indices[start + 4],
                0,
                "atlas padding must not become a stencil pixel"
            );
        }
    }

    use std::fmt::Write as _;

    use super::{
        MAX_OVERLAY_FRAME_COUNT, OverlaySpriteKey, resolve_body_frame, runtime_crate_sprite_keys,
        runtime_low_bridge_sprite_keys, runtime_tiberium_sprite_keys, stored_frame_offset,
        tiberium_image_key, wall_body_frame_count,
    };
    use crate::map::overlay::OverlayEntry;
    use crate::rules::crate_rules::CrateRules;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;
    use crate::rules::tiberium_type::TiberiumTypeRegistry;

    #[test]
    fn retail_destroyed_low_bridge_rows_draw_their_own_empty_art() {
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules()
            .expect("retail Battle rules beside the archives");
        let theater = crate::map::theater::load_theater(&mut assets, "SNOW").unwrap();
        let registry = retail.rules.overlay_registry();
        let render = |name: &str| {
            super::render_overlay_sprite(
                &assets,
                &theater.iso_palette,
                &OverlaySpriteKey {
                    name: name.to_owned(),
                    frame: 1,
                },
                theater.extension,
                "SNOW",
                registry,
                registry.flags_by_name(name).unwrap(),
            )
        };
        for (standing, destroyed) in [("LOBRDG26", "LOBRDG27"), ("LOBRDB26", "LOBRDB27")] {
            assert!(render(standing).is_some(), "{standing} draws frame 1");
            assert!(render(destroyed).is_none(), "{destroyed} draws nothing");
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_snow_wall_redirect_draws_no_body_for_empty_damage_frame() {
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XXmas.MAP",
            &IniFile::from_str("[GAWALL]\nImage=TIB01\n"),
        )
        .expect("retail Battle/XXmas owner with an authored Image override");
        let theater = crate::map::theater::load_theater(&mut assets, "SNOW").unwrap();
        let registry = retail.rules.overlay_registry();
        let flags = registry.flags_by_name("GAWALL").unwrap();
        assert_eq!(flags.damage_levels, 3);
        let (filename, shape) =
            super::load_overlay_shape(&assets, registry, "GAWALL", theater.extension, "SNOW")
                .unwrap();
        assert!(filename.eq_ignore_ascii_case("TIB01.SNO"));
        assert!(shape.frames[0].pixels.iter().any(|&pixel| pixel != 0));
        assert_eq!(
            (shape.frames[16].frame_width, shape.frames[16].frame_height),
            (0, 0)
        );
        let render = |frame| {
            super::render_overlay_sprite(
                &assets,
                &theater.unit_palette,
                &OverlaySpriteKey {
                    name: "GAWALL".to_owned(),
                    frame,
                },
                theater.extension,
                "SNOW",
                registry,
                flags,
            )
        };
        assert!(render(0).is_some(), "standing frame remains drawable");
        assert!(
            render(16).is_none(),
            "empty damage frame must not substitute0"
        );
    }

    #[test]
    fn retail_terrain_draws_uncompressed_bodies_and_skips_empty_frames() {
        use super::{terrain_body_key, terrain_shadow_key};
        use std::collections::HashSet;
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut retail = crate::rules::retail_ini_fixture::retail_battle_rules()
            .expect("retail Battle rules beside the archives");
        let theater = crate::map::theater::load_theater(&mut assets, "SNOW").unwrap();
        retail
            .rules
            .bind_terrain_assets(&assets, theater.extension, TerrainAssetLoadPhase::Fresh);
        let keys = |name: &str| {
            super::render_terrain_sprites(
                &assets,
                &theater.iso_palette,
                retail
                    .rules
                    .terrain_object_type_case_insensitive(name)
                    .unwrap(),
                retail.rules.terrain_shape_filename(name).unwrap(),
            )
            .into_iter()
            .map(|sprite| sprite.key)
            .collect::<HashSet<_>>()
        };
        assert_eq!(
            keys("SIGN03"),
            HashSet::from([
                terrain_body_key("SIGN03", 0),
                terrain_shadow_key("SIGN03", 0),
                terrain_body_key("SIGN03", 1),
            ])
        );
        assert_eq!(
            keys("TREE19"),
            HashSet::from([terrain_body_key("TREE19", 0)])
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_theater_spawner_atlas_ignores_rules_image_redirect() {
        use super::*;
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let patch = IniFile::from_str("[TIBTRE01]\nImage=TREE01\n");
        let mut retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "Hills.mmx",
            &patch,
        )
        .expect("retail scenario reader with the authored Image override");
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        retail
            .rules
            .bind_terrain_assets(&assets, theater.extension, TerrainAssetLoadPhase::Fresh);
        let source = ShpFile::from_bytes(assets.get_ref("TIBTRE01.TEM").unwrap()).unwrap();
        let sprites = render_terrain_sprites(
            &assets,
            &theater.unit_palette,
            retail
                .rules
                .terrain_object_type_case_insensitive("TIBTRE01")
                .unwrap(),
            retail.rules.terrain_shape_filename("TIBTRE01").unwrap(),
        );
        let packed = pack_overlay_pixels(&sprites, 4096);
        for (key, frame) in [
            (terrain_body_key("TIBTRE01", 0), &source.frames[0]),
            (
                terrain_shadow_key("TIBTRE01", 0),
                &source.frames[source.frames.len() / 2],
            ),
        ] {
            let entry = &packed.entries[&key];
            assert_eq!(
                entry.pixel_size,
                [f32::from(frame.frame_width), f32::from(frame.frame_height)]
            );
            let x = (entry.uv_origin[0] * packed.width as f32).round() as usize;
            let y = (entry.uv_origin[1] * packed.height as f32).round() as usize;
            let width = usize::from(frame.frame_width);
            for row in 0..usize::from(frame.frame_height) {
                let start = (y + row) * packed.width as usize + x;
                assert_eq!(
                    packed.source_indices[start..start + width],
                    frame.pixels[row * width..(row + 1) * width],
                    "{key:?}: physical own-ID body/stencil source"
                );
            }
        }
    }

    #[test]
    fn wall_stored_frame_origin_preserves_authored_pixels_without_canvas_padding() {

        assert_eq!(stored_frame_offset(78, 70, 17, 17, -12.0), (-22.0, -30.0));
        assert_eq!(stored_frame_offset(78, 70, 12, 23, -12.0), (-27.0, -24.0));

        assert_eq!(stored_frame_offset(79, 71, 17, 17, -12.0), (-22.0, -30.0));
    }

    const LOW_BRIDGE_FRAME_SIZES: [(u16, u16); 6] =
        [(0, 0), (120, 70), (0, 0), (0, 0), (0, 0), (0, 0)];

    #[test]
    fn startup_crate_preload_follows_resolved_identity_and_native_mark_data() {
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=FLAGGED\n1=PLAIN\n2=LANDBOX\n\
             [FLAGGED]\nCrate=yes\n[PLAIN]\n[LANDBOX]\nLand=Tiberium\n",
        );
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let rules = CrateRules {
            wood_crate_img: Some("PLAIN".to_owned()),
            crate_img: Some("FLAGGED".to_owned()),
            water_crate_img: Some("LANDBOX".to_owned()),
            ..CrateRules::default()
        };

        let keys = runtime_crate_sprite_keys(&registry, &rules);
        assert!(keys.contains(&OverlaySpriteKey {
            name: "FLAGGED".to_owned(),
            frame: 0,
        }));
        assert!(keys.contains(&OverlaySpriteKey {
            name: "PLAIN".to_owned(),
            frame: 0,
        }));

        assert!(keys.contains(&OverlaySpriteKey {
            name: "LANDBOX".to_owned(),
            frame: 1,
        }));
        assert_eq!(keys.len(), 3);

        let resource_ini = IniFile::from_str(
            "[OverlayTypes]\n0=TIBBOX\n1=ROADTIB\n\
             [TIBBOX]\nLand=Tiberium\nTiberium=yes\n[ROADTIB]\nLand=Road\nTiberium=yes\n",
        );
        let resource_registry = OverlayTypeRegistry::from_ini(&resource_ini, None);
        let resource_rules = CrateRules {
            wood_crate_img: Some("TIBBOX".to_owned()),
            crate_img: Some("ROADTIB".to_owned()),
            water_crate_img: Some("ROADTIB".to_owned()),
            ..CrateRules::default()
        };
        let resource_keys = runtime_crate_sprite_keys(&resource_registry, &resource_rules);
        for frame in 0..=11 {
            assert!(resource_keys.contains(&tiberium_image_key("TIBBOX", frame)));
        }
        assert!(resource_keys.contains(&tiberium_image_key("ROADTIB", 0)));
        assert_eq!(resource_keys.len(), 13);
    }

    #[test]
    fn startup_crate_preload_includes_special_mark_outputs() {
        let mut low_ini = String::from("[OverlayTypes]\n");
        for id in 0..=0x7Au8 {
            let name = if id == 0x7A {
                "LOWTRIGGER".to_owned()
            } else {
                format!("OV{id:03}")
            };
            writeln!(&mut low_ini, "{id}={name}").unwrap();
        }
        let low_registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&low_ini), None);
        let low_rules = CrateRules {
            wood_crate_img: Some("LOWTRIGGER".to_owned()),
            crate_img: Some("LOWTRIGGER".to_owned()),
            water_crate_img: Some("LOWTRIGGER".to_owned()),
            ..CrateRules::default()
        };
        let low_keys = runtime_crate_sprite_keys(&low_registry, &low_rules);
        for id in [0x5C, 0x4A, 0x4B, 0x4C, 0x4D] {
            let name = low_registry.name(id).unwrap().to_owned();
            for frame in 0..=2 {
                assert!(low_keys.contains(&OverlaySpriteKey {
                    name: name.clone(),
                    frame,
                }));
            }
        }

        let mut high_ini = String::from("[OverlayTypes]\n");
        for id in 0..=0x18u8 {
            let name = if id == 0x18 {
                "HIGHANCHOR".to_owned()
            } else {
                format!("OV{id:03}")
            };
            writeln!(&mut high_ini, "{id}={name}").unwrap();
        }
        high_ini.push_str("[HIGHANCHOR]\nCrate=yes\n");
        let high_registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&high_ini), None);
        let high_rules = CrateRules {
            wood_crate_img: Some("HIGHANCHOR".to_owned()),
            crate_img: Some("HIGHANCHOR".to_owned()),
            water_crate_img: Some("HIGHANCHOR".to_owned()),
            ..CrateRules::default()
        };
        let high_keys = runtime_crate_sprite_keys(&high_registry, &high_rules);
        assert!(
            high_keys.is_empty(),
            "high startup identities are rooted in BridgeAtlas, never OverlayAtlas"
        );
    }

    #[test]
    fn low_bridge_flank_columns_draw_nothing() {

        assert_eq!(
            resolve_body_frame(0, &LOW_BRIDGE_FRAME_SIZES),
            None,
            "left flank must draw nothing"
        );
        assert_eq!(
            resolve_body_frame(1, &LOW_BRIDGE_FRAME_SIZES),
            Some(1),
            "middle column carries the deck sprite"
        );
        assert_eq!(
            resolve_body_frame(2, &LOW_BRIDGE_FRAME_SIZES),
            None,
            "right flank must draw nothing"
        );
    }

    #[test]
    fn missing_frames_draw_nothing_without_a_shadow_half_cap() {

        let wall: Vec<(u16, u16)> = vec![(30, 30); 16];
        assert_eq!(resolve_body_frame(15, &wall), Some(15));
        assert_eq!(resolve_body_frame(0x2F, &wall), None);
    }

    #[test]
    fn wall_preload_spans_every_reachable_damage_stage() {

        assert_eq!(wall_body_frame_count(3), 48);
        assert!(
            wall_body_frame_count(3) > 0x2F,
            "GAWALL damage stage 2 + all four neighbours must be preloaded"
        );

        assert_eq!(wall_body_frame_count(2), 32);
        assert!(wall_body_frame_count(2) > 0x1F);

        assert_eq!(wall_body_frame_count(1), 16);
        assert_eq!(wall_body_frame_count(0), 16);

        assert_eq!(wall_body_frame_count(i32::MAX), MAX_OVERLAY_FRAME_COUNT);
        assert_eq!(wall_body_frame_count(i32::MIN), 16);
    }

    #[test]
    fn gsi_04_13_overlay_atlas_preloads_live_low_bridge_identities_and_data() {
        let mut text = String::from("[OverlayTypes]\n");
        for overlay_id in 0u16..=238 {
            let name = match overlay_id {
                24 => "BRIDGE1".to_string(),
                25 => "BRIDGE2".to_string(),
                74..=101 => format!("LOBRDG{:02}", overlay_id - 73),
                122..=125 => format!("LOBRDGE{}", overlay_id - 121),
                205..=232 => format!("LOBRDB{:02}", overlay_id - 204),
                233..=236 => format!("LOBRDGB{}", overlay_id - 232),
                237 => "BRIDGEB1".to_string(),
                238 => "BRIDGEB2".to_string(),
                _ => format!("DUMMY{overlay_id}"),
            };
            text.push_str(&format!("{overlay_id}={name}\n"));
        }
        let registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&text), None);
        let overlays = [OverlayEntry {
            rx: 10,
            ry: 11,
            overlay_id: 0x4A,
            frame: 7,
        }];

        let keys = runtime_low_bridge_sprite_keys(&overlays, &registry);

        for (name, frame) in [
            ("LOBRDG07", 7),
            ("LOBRDG27", 7),
            ("LOBRDG27", 0),
            ("LOBRDB27", 7),
        ] {
            assert!(
                keys.contains(&OverlaySpriteKey {
                    name: name.to_string(),
                    frame,
                }),
                "missing runtime atlas key {name}:{frame}"
            );
        }
        assert!(
            !keys.iter().any(|key| key.name == "BRIDGE1"),
            "high bridges remain in the dedicated bridge atlas"
        );
    }

    #[test]
    fn gsi_13_05_overlay_atlas_preloads_every_parsed_flat_resource_density_key() {
        let mut text = String::from(
            "[Tiberiums]\n0=Riparius\n1=Cruentus\n\
             [Riparius]\nImage=1\n\
             [Cruentus]\nImage=2\n\
             [OverlayTypes]\n",
        );
        let mut resource_names = Vec::new();
        for overlay_id in 0..=113 {
            let name = match overlay_id {
                27..=38 => format!("GEM{:02}", overlay_id - 26),
                102..=113 => format!("TIB{:02}", overlay_id - 101),
                _ => format!("FILL{overlay_id:03}"),
            };
            text.push_str(&format!("{overlay_id}={name}\n"));
            if matches!(overlay_id, 27..=38 | 102..=113) {
                resource_names.push(name);
            }
        }
        for name in resource_names {
            let flag = if name == "GEM01" { "no" } else { "yes" };
            text.push_str(&format!("[{name}]\nTiberium={flag}\n"));
        }
        let ini = IniFile::from_str(&text);
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&ini);

        let keys = runtime_tiberium_sprite_keys(&overlays, &tiberiums);

        assert!(keys.contains(&OverlaySpriteKey {
            name: "GEM01".into(),
            frame: 11
        }));
        assert_eq!(
            keys.len(),
            300,
            "288 resource keys plus 12 ordinary flat frames"
        );
        for (name, frame) in [("TIB05", 8), ("GEM01", 11)] {
            assert!(keys.contains(&tiberium_image_key(name, frame)));
        }
    }

    #[test]
    fn rubble_picture_draws_the_frame_the_shp_arm_selects() {
        use super::*;
        use crate::render::picture_atlas::{GamePictureFrames, LIT_INDEX};
        use crate::rules::building_rubble::{RUBBLE_BODY_FRAME, RubbleArt};

        let frames = (0..8u8)
            .map(|i| {
                let mut frame = vec![0u8; 8 * 2 * 4];
                let at = (8 + usize::from(i)) * 4;
                frame[at..at + 4].copy_from_slice(&[10 * i, 0, 0, 255]);
                frame
            })
            .collect();
        let picture = GamePictureFrames::shrink(
            crate::assets::picture_file::PictureFrames {
                width: 8,
                height: 2,
                frames,
            },
            None,
            None,
        )
        .unwrap();
        let art = RubbleArt {
            shp: "ruin.png".into(),
            body_frame: RUBBLE_BODY_FRAME,
            shadow_frame: 7,
            picture: Some(crate::rules::art_data::PictureDecl {
                file: "ruin.png".into(),
                size: None,
            }),
        };

        let sprite = render_rubble_picture(&picture, &art).unwrap();
        assert_eq!(sprite.key, rubble_key("ruin.png", RUBBLE_BODY_FRAME));
        assert_eq!((sprite.width, sprite.height), (1, 1));
        assert_eq!(sprite.rgba, [30, 0, 0, 255], "frame 3, not frame 0");
        assert_eq!(sprite.source_indices, [LIT_INDEX]);

        assert_eq!((sprite.offset_x, sprite.offset_y), (-1.0, 0.0));
        assert_eq!(sprite.draw_point_offset, [1, 0]);
        assert!(!sprite.extended);
    }

    #[test]
    fn terrain_picture_pairs_each_stage_with_its_second_half_shadow() {
        use super::*;
        use crate::render::picture_atlas::GamePictureFrames;

        let frames = (0..4u8)
            .map(|i| {
                let mut frame = vec![0u8; 4 * 4];
                let at = usize::from(i) * 4;
                frame[at..at + 4].copy_from_slice(&[10 * (i + 1), 0, 0, 255]);
                frame
            })
            .collect();
        let picture = GamePictureFrames::shrink(
            crate::assets::picture_file::PictureFrames {
                width: 4,
                height: 1,
                frames,
            },
            None,
            None,
        )
        .unwrap();
        let tree = TerrainObjectType::from_ini_section_with_tree_strength(
            "TREE",
            crate::rules::ini_parser::IniFile::from_str("[TREE]\nStrength=1\n")
                .section("TREE")
                .unwrap(),
            1,
        );

        let sprites = render_terrain_picture(&picture, &tree);
        let red = |key: OverlaySpriteKey| {
            sprites
                .iter()
                .find(|sprite| sprite.key == key)
                .map(|sprite| sprite.rgba[0])
        };
        assert_eq!(sprites.len(), 4);
        assert_eq!(red(terrain_body_key("TREE", 0)), Some(10));
        assert_eq!(red(terrain_shadow_key("TREE", 0)), Some(30));
        assert_eq!(red(terrain_body_key("TREE", 1)), Some(20));
        assert_eq!(red(terrain_shadow_key("TREE", 1)), Some(40));
    }
}
