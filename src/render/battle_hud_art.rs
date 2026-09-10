use anyhow::{Context, Result};
use image::RgbaImage;

use crate::render::atlas_growth::ShelfCursor;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::ui::battle_hud_mod::{BattleHudMod, HudArtSlot};
use crate::ui::sidebar::Rect;

const SOURCES: [(HudArtSlot, &[u8]); 6] = [
    (HudArtSlot::Map, include_bytes!("hud_assets/map.png")),
    (
        HudArtSlot::Control,
        include_bytes!("hud_assets/control.png"),
    ),
    (HudArtSlot::Active, include_bytes!("hud_assets/active.png")),
    (HudArtSlot::Panel, include_bytes!("hud_assets/panel.png")),
    (HudArtSlot::Queued, include_bytes!("hud_assets/queued.png")),
    (
        HudArtSlot::Utility,
        include_bytes!("hud_assets/utility.png"),
    ),
];

const MAX_TILE_EDGE: u32 = 320;
const ATLAS_EDGE: u32 = 1024;
const OPACITY: f32 = 1.0;

#[derive(Clone, Copy)]
struct AtlasTile {
    origin: [f32; 2],
    size: [f32; 2],
}

pub(crate) struct BattleHudAtlas {
    pub(crate) texture: BatchTexture,
    pub(crate) accent: [f32; 3],
    opacity: f32,
    tiles: [AtlasTile; SOURCES.len()],
    solid: AtlasTile,
}

#[derive(Clone, Copy)]
pub(crate) struct Paint {
    pub(crate) camera: [f32; 2],
    pub(crate) tint: [f32; 3],
    pub(crate) depth: f32,
}

impl BattleHudAtlas {
    pub(crate) fn load(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        customization: Option<&BattleHudMod>,
    ) -> Result<Self> {
        let mut shelf = ShelfCursor::with_padding(ATLAS_EDGE, ATLAS_EDGE, 2);
        let mut atlas = RgbaImage::new(ATLAS_EDGE, ATLAS_EDGE);
        let solid = copy_tile(
            &mut atlas,
            &mut shelf,
            &RgbaImage::from_pixel(4, 4, image::Rgba([255; 4])),
        )?;
        let mut tiles = [solid; SOURCES.len()];
        for (i, (slot, stock)) in SOURCES.into_iter().enumerate() {
            let replacement = customization
                .and_then(|hud| hud.art(slot))
                .and_then(|bytes| match decode(bytes) {
                    Ok(image) => Some(image),
                    Err(error) => {
                        log::warn!("Ignoring invalid JIMAO battle HUD image {slot:?}: {error:#}");
                        None
                    }
                });
            let image = match replacement {
                Some(image) => image,
                None => decode(stock).with_context(|| format!("load JIMAO battle HUD {slot:?}"))?,
            };
            tiles[i] = copy_tile(&mut atlas, &mut shelf, &image)?;
        }
        // Keeping tile padding in the texture prevents filtering adjacent sprites.
        let height = shelf.used_height();
        let pixels = &atlas.as_raw()[..(ATLAS_EDGE * height * 4) as usize];
        let texture = batch.create_texture(gpu, pixels, ATLAS_EDGE, height);
        Ok(Self {
            texture,
            accent: customization
                .and_then(|hud| hud.style.accent)
                .map_or([0.43, 0.87, 0.73], |rgb| {
                    rgb.map(|channel| f32::from(channel) / 255.0)
                }),
            opacity: customization
                .and_then(|hud| hud.style.opacity)
                .map_or(OPACITY, |opacity| f32::from(opacity) / 100.0),
            tiles,
            solid,
        })
    }

    pub(crate) fn plate(
        &self,
        sprites: &mut Vec<SpriteInstance>,
        slot: HudArtSlot,
        rect: Rect,
        paint: Paint,
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let tile = self.tiles[SOURCES
            .iter()
            .position(|(known, _)| *known == slot)
            .expect("HUD art slot")];
        let partitions = |start: f32, extent: f32, source: f32| {
            let source_edge = (source * 0.16).clamp(1.0, 30.0);
            let frame_edge = (source_edge * 0.5).min(extent * 0.25);
            (
                [
                    start,
                    start + frame_edge,
                    start + extent - frame_edge,
                    start + extent,
                ],
                [0.0, source_edge, source - source_edge, source],
            )
        };
        let (x, sx) = partitions(rect.x, rect.w, tile.size[0]);
        let (y, sy) = partitions(rect.y, rect.h, tile.size[1]);
        for row in 0..3 {
            for column in 0..3 {
                let w = x[column + 1] - x[column];
                let h = y[row + 1] - y[row];
                sprites.push(self.sprite(
                    Rect {
                        x: x[column],
                        y: y[row],
                        w,
                        h,
                    },
                    [
                        tile.origin[0] + sx[column],
                        tile.origin[1] + sy[row],
                        sx[column + 1] - sx[column],
                        sy[row + 1] - sy[row],
                    ],
                    paint,
                    self.opacity,
                ));
            }
        }
    }

    pub(crate) fn fill(
        &self,
        sprites: &mut Vec<SpriteInstance>,
        rect: Rect,
        paint: Paint,
        alpha: f32,
    ) {
        if rect.w > 0.0 && rect.h > 0.0 {
            let [x, y] = self.solid.origin;
            sprites.push(self.sprite(rect, [x + 1.0, y + 1.0, 2.0, 2.0], paint, alpha));
        }
    }

    fn sprite(
        &self,
        rect: Rect,
        [x, y, w, h]: [f32; 4],
        paint: Paint,
        alpha: f32,
    ) -> SpriteInstance {
        let width = self.texture.width as f32;
        let height = self.texture.height as f32;
        SpriteInstance {
            position: [rect.x + paint.camera[0], rect.y + paint.camera[1]],
            size: [rect.w, rect.h],
            uv_origin: [x / width, y / height],
            uv_size: [w / width, h / height],
            depth: paint.depth,
            tint: paint.tint,
            alpha,
            ..Default::default()
        }
    }
}

fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    let mut image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("decode HUD PNG")?
        .into_rgba8();
    let (width, height) = image.dimensions();
    anyhow::ensure!(width >= 4 && height >= 4, "battle HUD sprite is too small");
    let size = width.max(height);
    if size > MAX_TILE_EDGE {
        image = image::imageops::resize(
            &image,
            (width * MAX_TILE_EDGE / size).max(4),
            (height * MAX_TILE_EDGE / size).max(4),
            image::imageops::FilterType::Lanczos3,
        );
    }
    Ok(image)
}

fn copy_tile(
    atlas: &mut RgbaImage,
    shelf: &mut ShelfCursor,
    image: &RgbaImage,
) -> Result<AtlasTile> {
    let (width, height) = image.dimensions();
    let [left, top] = shelf
        .place(width + 2, height + 2)
        .context("battle HUD atlas is full")?;
    for y in 0..height + 2 {
        for x in 0..width + 2 {
            let source_x = x.saturating_sub(1).min(width - 1);
            let source_y = y.saturating_sub(1).min(height - 1);
            atlas.put_pixel(left + x, top + y, *image.get_pixel(source_x, source_y));
        }
    }
    Ok(AtlasTile {
        origin: [(left + 1) as f32, (top + 1) as f32],
        size: [width as f32, height as f32],
    })
}
