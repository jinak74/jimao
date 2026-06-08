use std::collections::HashMap;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::picture_atlas::{PictureSource, PictureSources};
use crate::render::selection_overlay::CenteredShapeStrip;
use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::production::BuildingPlacementPreview;

#[derive(Default)]
pub(crate) struct PlacementPreviewArt {
    cache: HashMap<PreviewKey, Option<CachedPreview>>,
    current: Option<PreviewKey>,

    unit_palette: Option<Palette>,
    unit_palette_loaded: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct PreviewKey {
    type_id: String,
    shape: Option<String>,
    palette: Option<String>,
    remap: Option<HouseColorIndex>,
    theater_name: String,
    theater_ext: String,
}

struct CachedPreview {
    strip: CenteredShapeStrip,

    default_frame: usize,
}

impl PlacementPreviewArt {

    pub(crate) fn reset(&mut self) {
        self.cache.clear();
        self.current = None;
        self.unit_palette = None;
        self.unit_palette_loaded = false;
    }

    pub(crate) fn current_texture(&self) -> Option<&BatchTexture> {
        self.cache
            .get(self.current.as_ref()?)?
            .as_ref()
            .map(|cached| cached.strip.texture())
    }

    pub(crate) fn build_instance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &RuleSet,
        type_id: &str,
        object: &ObjectType,
        theater_name: &str,
        theater_ext: &str,
        remap_house: Option<HouseColorIndex>,
        point: (f32, f32),
        alpha: f32,
    ) -> Option<SpriteInstance> {
        let key = PreviewKey {
            type_id: type_id.to_owned(),
            shape: object.placement_preview_shape().map(str::to_owned),
            palette: object.placement_preview_palette().map(str::to_owned),
            remap: remap_house,
            theater_name: theater_name.to_owned(),
            theater_ext: theater_ext.to_owned(),
        };
        if !self.cache.contains_key(&key) {
            let loaded = self.load_preview(
                device,
                queue,
                batch,
                assets,
                rules,
                type_id,
                object,
                theater_name,
                theater_ext,
                remap_house,
            );
            self.cache.insert(key.clone(), loaded);
        }
        let cached = self.cache.get(&key)?.as_ref()?;
        let frames = cached.strip.frame_count();
        if frames == 0 {
            return None;
        }
        let last = frames - 1;
        let frame = object
            .placement_preview_shape_frame()
            .map_or(cached.default_frame, |frame| frame.max(0) as usize)
            .min(last);
        let mut instance = cached.strip.instance(frame, point, 0.0)?;
        instance.alpha = alpha;
        self.current = Some(key);
        Some(instance)
    }

    fn load_preview(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &RuleSet,
        type_id: &str,
        object: &ObjectType,
        theater_name: &str,
        theater_ext: &str,
        remap_house: Option<HouseColorIndex>,
    ) -> Option<CachedPreview> {
        if !self.unit_palette_loaded {
            self.unit_palette =
                crate::map::theater::load_theater_unit_and_iso_palettes(assets, theater_name)
                    .map(|(unit, _)| unit);
            self.unit_palette_loaded = true;
        }
        let unit_palette = self.unit_palette.clone()?;
        let palette = if object.placement_preview_remap() {
            match remap_house {
                Some(house) if house != NO_REMAP => {
                    unit_palette.with_house_colors(rules.house_color_ramps.ramp(house))
                }
                _ => unit_palette,
            }
        } else {
            object
                .placement_preview_palette()

                .and_then(|name| {
                    load_named_palette(assets, &theater_name_with_suffix(name, theater_ext))
                })
                .unwrap_or(unit_palette)
        };

        if let Some(name) = object.placement_preview_shape() {
            let name = with_extension(&theater_name_with_suffix(name, theater_ext), "shp");
            if let Some(strip) = load_strip(device, queue, batch, assets, &[name], &palette) {
                return Some(CachedPreview {
                    strip,
                    default_frame: 0,
                });
            }
        }

        let art = rules.art();

        if let Some(body) = crate::render::sprite_atlas::object_picture(art, rules, type_id) {
            let ramp = remap_house
                .filter(|&house| object.placement_preview_remap() && house != NO_REMAP)
                .map(|house| rules.house_color_ramps.ramp(house));
            let mut pictures = PictureSources::default();
            let mut load = |source: &PictureSource| {
                let frames = pictures.frames(source, art, assets, theater_name)?;
                CenteredShapeStrip::from_picture_on_device(device, queue, batch, frames, ramp)
            };
            if let Some(strip) =
                crate::render::sprite_atlas::buildup_picture(art, Some(rules), type_id)
                    .and_then(|buildup| load(&buildup))
            {
                let default_frame = (strip.frame_count() / 2).saturating_sub(1);
                return Some(CachedPreview {
                    strip,
                    default_frame,
                });
            }
            return Some(CachedPreview {
                strip: load(&body)?,
                default_frame: 0,
            });
        }
        let buildup_candidates = crate::render::sprite_atlas::buildup_shp_candidates(
            art,
            Some(rules),
            type_id,
            theater_name,
        );
        if let Some(strip) = load_strip(device, queue, batch, assets, &buildup_candidates, &palette)
        {

            let default_frame = (strip.frame_count() / 2).saturating_sub(1);
            return Some(CachedPreview {
                strip,
                default_frame,
            });
        }

        let image_id = art.resolve_effective_image_id(type_id, &object.image);
        let body_candidates = crate::rules::art_data::building_body_shp_candidates(
            Some(art),
            &object.image,
            &image_id,
            theater_ext,
            theater_name,
        );
        let strip = load_strip(device, queue, batch, assets, &body_candidates, &palette)?;
        Some(CachedPreview {
            strip,
            default_frame: 0,
        })
    }
}

pub(crate) fn preview_screen_point(
    preview: &BuildingPlacementPreview,
    offset: [i32; 3],
) -> Option<(f32, f32)> {
    let anchor = (preview.rx, preview.ry);
    let level = preview
        .cells
        .iter()
        .find(|cell| cell.coord == anchor)
        .or_else(|| preview.cells.first())
        .map(|cell| cell.level)?;
    let z = i32::from(level)
        .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
        .wrapping_add(offset[2]);
    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(preview.rx),
            y: i32::from(preview.ry),
        },
        z,
    );
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(center.x, center.y, center.z);
    let correction =
        crate::render::locomotor_visual::building_terrain_correction(i32::from(level as i8));
    Some((
        sx + offset[0] as f32,
        sy + offset[1] as f32 - correction as f32,
    ))
}

fn theater_name_with_suffix(name: &str, theater_ext: &str) -> String {
    name.replacen("~~~", theater_ext, 1)
}

fn with_extension(name: &str, extension: &str) -> String {
    if name
        .to_ascii_lowercase()
        .ends_with(&format!(".{extension}"))
    {
        name.to_owned()
    } else {
        format!("{name}.{extension}")
    }
}

fn load_named_palette(assets: &AssetManager, name: &str) -> Option<Palette> {
    Palette::from_bytes(assets.get_ref(name)?).ok()
}

fn load_strip(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    assets: &AssetManager,
    candidates: &[String],
    palette: &Palette,
) -> Option<CenteredShapeStrip> {
    for name in candidates {
        let Some(bytes) = assets.get_ref(name) else {
            continue;
        };
        let Ok(shp) = ShpFile::from_bytes(bytes) else {
            continue;
        };
        if let Some(strip) =
            CenteredShapeStrip::from_shp_on_device(device, queue, batch, &shp, palette)
        {
            return Some(strip);
        }
    }
    None
}
