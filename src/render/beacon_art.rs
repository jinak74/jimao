use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::{Color, Palette};
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, SpriteInstance};
use crate::render::palette_light::PaletteLight;
use crate::render::picture_atlas::PictureSprite;
use crate::render::selection_overlay::CenteredShapeStrip;
use crate::render::sidebar_chrome::side_mix_file;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeaconDraw {

    pub house: usize,

    pub coord: [i32; 3],
    pub selected: bool,
}

pub struct BeaconArt {

    tactical: Vec<Option<CenteredShapeStrip>>,
    tactical_frames: u32,
    radar: Option<ShpFile>,

    radar_colors: Vec<[[u8; 4]; 256]>,

    radar_picture: Option<RadarPicture>,
}

struct RadarPicture {
    canvas: [u32; 2],
    frames: u32,
    rows: Vec<Vec<Option<PictureSprite>>>,
}

impl BeaconArt {
    pub fn house_count(&self) -> usize {
        self.tactical.len()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        side_index: i32,
        ares: bool,
        unit_palette: Option<&Palette>,
        ramps: &[[Color; 16]],
        sizes: crate::render::interface_picture::PictureSizes<'_>,
    ) -> Self {
        let file = |name: &str| side_mix_file(assets, side_index, ares, name);
        let shape = |name| {
            use crate::render::shell_ui_style_assets::{decode_ui_shp, ui_art_candidates};
            if assets.mod_selected() {
                ui_art_candidates(assets, name)
                    .find_map(|asset| decode_ui_shp(asset.bytes).ok())
                    .or_else(|| decode_ui_shp(side_mix_file(assets, side_index, ares, name)?).ok())
            } else {
                ShpFile::from_bytes(side_mix_file(assets, side_index, ares, name)?).ok()
            }
        };
        let palettes: Vec<Palette> = unit_palette
            .map(|base| {
                ramps
                    .iter()
                    .map(|ramp| base.with_house_colors(ramp))
                    .collect()
            })
            .unwrap_or_default();

        let picture = |name, shp: Option<&ShpFile>| {
            let shape = shp.map(crate::render::interface_picture::ArtShape::of_shp);
            crate::render::interface_picture::find(name, shape, sizes, true, file)?.game_frames()
        };
        let tactical_shape = shape("pbeacon.shp");
        let tactical_picture = picture("pbeacon.shp", tactical_shape.as_ref());
        let tactical = palettes
            .iter()
            .zip(ramps)
            .map(|(palette, ramp)| match &tactical_picture {
                Some(frames) => CenteredShapeStrip::from_picture_on_device(
                    device,
                    queue,
                    batch,
                    frames,
                    Some(ramp),
                ),
                None => CenteredShapeStrip::from_shp_on_device(
                    device,
                    queue,
                    batch,
                    tactical_shape.as_ref()?,
                    palette,
                ),
            })
            .collect();
        let convert = PaletteLight::color_scheme([1000; 3], 1000);
        let radar_colors = palettes
            .iter()
            .map(|palette| {
                std::array::from_fn(|index| {
                    let color = palette.color(index as u8);
                    let word = convert.rgb565([color.r, color.g, color.b], index as u8, 127);
                    let [r, g, b] = crate::render::native_surface_format::RGB565.unpack_rgb8(word);
                    [r, g, b, 255]
                })
            })
            .collect();
        let radar = shape("rdrbeacn.shp");
        let radar_picture = picture("rdrbeacn.shp", radar.as_ref()).map(|frames| RadarPicture {
            canvas: frames.canvas,
            frames: frames.frame_count() as u32,
            rows: ramps
                .iter()
                .take(palettes.len())
                .map(|ramp| {
                    (0..frames.frame_count())
                        .map(|frame| {
                            frames.sprite(
                                frame,
                                crate::render::picture_atlas::HouseColor::Baked(ramp),
                            )
                        })
                        .collect()
                })
                .collect(),
        });

        if tactical_shape.is_none() && tactical_picture.is_none() {
            log::warn!("Failed to load BeaconArt");
        }
        if radar.is_none() && radar_picture.is_none() {
            log::warn!("Failed to load RadarBeaconArt");
        }
        let tactical_frames = match (&tactical_picture, &tactical_shape) {
            (Some(frames), _) => frames.frame_count() as u32,
            (None, Some(shp)) => shp.frames.len() as u32,
            (None, None) => 0,
        };
        Self {
            tactical,
            tactical_frames,
            radar,
            radar_colors,
            radar_picture,
        }
    }

    pub fn tactical_strip(&self, house: usize) -> Option<&CenteredShapeStrip> {
        self.tactical.get(house)?.as_ref()
    }

    pub fn tactical_instance(&self, beacon: &BeaconDraw, frame: u32) -> Option<SpriteInstance> {
        let index = tactical_frame(self.tactical_frames, beacon.selected, frame)?;
        let [x, y, z] = beacon.coord;
        let point = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
        let mut instance = self
            .tactical_strip(beacon.house)?
            .instance(index, point, 0.0)?;
        instance.palette_light = PaletteLight::color_scheme([1000; 3], 1000);
        Some(instance)
    }

    pub fn blit_radar(
        &self,
        house: usize,
        frame: u32,
        center: (i32, i32),
        mut put: impl FnMut((i32, i32), [u8; 4]),
    ) {
        if let Some(picture) = &self.radar_picture {
            let Some(index) = radar_frame(picture.frames, frame) else {
                return;
            };
            let Some(sprite) = picture
                .rows
                .get(house)
                .and_then(|sprites| sprites.get(index))
                .and_then(Option::as_ref)
            else {
                return;
            };

            let convert = PaletteLight::color_scheme([1000; 3], 1000);
            let origin = (
                center.0 - (picture.canvas[0] / 2) as i32 + sprite.origin[0] as i32,
                center.1 - (picture.canvas[1] / 2) as i32 + sprite.origin[1] as i32,
            );
            let width = sprite.size[0] as usize;
            for (offset, &index) in sprite.indices.iter().enumerate() {
                if index != 0 {
                    let rgb = &sprite.rgba[offset * 4..offset * 4 + 3];
                    let word = convert.rgb565([rgb[0], rgb[1], rgb[2]], index, 127);
                    let [r, g, b] = crate::render::native_surface_format::RGB565.unpack_rgb8(word);
                    let pixel = (
                        origin.0 + (offset % width) as i32,
                        origin.1 + (offset / width) as i32,
                    );
                    put(pixel, [r, g, b, 255]);
                }
            }
            return;
        }
        let (Some(shp), Some(colors)) = (self.radar.as_ref(), self.radar_colors.get(house)) else {
            return;
        };
        let Some(index) = radar_frame(shp.frames.len() as u32, frame) else {
            return;
        };
        let Some(shape) = shp.frames.get(index) else {
            return;
        };
        let origin = (
            center.0 - i32::from(shp.width / 2) + i32::from(shape.frame_x),
            center.1 - i32::from(shp.height / 2) + i32::from(shape.frame_y),
        );
        let width = usize::from(shape.frame_width).max(1);
        for (offset, &index) in shape.pixels.iter().enumerate() {
            if index != 0 {
                let pixel = (
                    origin.0 + (offset % width) as i32,
                    origin.1 + (offset / width) as i32,
                );
                put(pixel, colors[usize::from(index)]);
            }
        }
    }
}

fn tactical_frame(frames: u32, selected: bool, counter: u32) -> Option<usize> {
    let half = frames / 2;
    (half != 0).then(|| (if selected { half } else { 0 } + counter % half) as usize)
}

fn radar_frame(frames: u32, counter: u32) -> Option<usize> {
    let period = frames.checked_mul(4).filter(|period| *period != 0)?;
    let frame = counter % period;
    (frame < frames).then_some(frame as usize)
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn selection_picks_the_second_half_and_the_radar_blinks_one_in_four() {
        assert_eq!(tactical_frame(16, false, 19), Some(3));
        assert_eq!(tactical_frame(16, true, 19), Some(11));
        assert_eq!(tactical_frame(1, true, 5), None, "half of one frame");
        assert_eq!(radar_frame(5, 24), Some(4));
        assert_eq!(radar_frame(5, 25), None);
        assert_eq!(radar_frame(5, 40), Some(0));
    }

    #[test]
    fn retail_beacon_art_comes_from_each_sides_mix_group() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        for side in 0..3 {
            for name in ["pbeacon.shp", "rdrbeacn.shp"] {
                let shape = side_mix_file(&assets, side, false, name)
                    .and_then(|bytes| ShpFile::from_bytes(bytes).ok());
                assert!(
                    shape.is_some_and(|shp| !shp.frames.is_empty()),
                    "side {side} {name}"
                );
            }
        }
    }
}
