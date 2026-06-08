use anyhow::{Context, Result, ensure};

use super::headquarters_typography::HeadquartersFont;
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::assets::picture_file::PictureFrames;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::ui::shell::geom::RectPx;

macro_rules! art {
    ($name:literal) => {
        include_bytes!(concat!("headquarters_assets/", $name))
    };
}

#[derive(Clone, Copy)]
pub(crate) enum Scene {
    Home,
    Setup,
    Campaign,
    Skirmish,
    Frontline,
    Briefing,
    Training,
    Debrief,
}

#[derive(Clone, Copy)]
pub(crate) enum ButtonTone {
    Primary,
    Secondary,
}

pub(crate) struct HeadquartersArt {
    scenes: [BatchTexture; 8],
    buttons: BatchTexture,
    panel: BatchTexture,
    pub(crate) font: HeadquartersFont,
    pub(crate) fill: BatchTexture,
}

impl HeadquartersArt {
    pub(crate) fn load(gpu: &GpuContext, batch: &BatchRenderer) -> Result<Self> {
        let image = |bytes| -> Result<BatchTexture> {
            let image = PictureFrames::decode(bytes)?;
            let pixels = image.frames.first().context("empty headquarters image")?;
            Ok(batch.create_texture(gpu, pixels, image.width, image.height))
        };
        Ok(Self {
            scenes: [
                image(art!("command-base.webp"))?,
                image(art!("material-archive.webp"))?,
                image(art!("campaign-relay.webp"))?,
                image(art!("skirmish-training.webp"))?,
                image(art!("frontline.webp"))?,
                image(art!("briefing.webp"))?,
                image(art!("training.webp"))?,
                image(art!("debrief.webp"))?,
            ],
            buttons: button_atlas(gpu, batch)?,
            panel: batch.create_texture(gpu, &[15, 25, 24, 255], 1, 1),
            font: HeadquartersFont::new(gpu, batch)?,
            fill: batch.create_texture(gpu, &[255; 4], 1, 1),
        })
    }

    pub(crate) fn backdrop(
        &self,
        scene: Scene,
        bounds: RectPx,
        alpha: f32,
        depth: f32,
    ) -> TexturedDraw<'_> {
        let texture = &self.scenes[scene as usize];
        let image = texture.width as f32 / texture.height as f32;
        let destination = bounds.w.max(1) as f32 / bounds.h.max(1) as f32;
        let uv_size = [
            (destination / image).min(1.0),
            (image / destination).min(1.0),
        ];
        let uv_origin = [(1.0 - uv_size[0]) * 0.5, (1.0 - uv_size[1]) * 0.5];
        TexturedDraw {
            texture,
            instances: vec![SpriteInstance {
                uv_origin,
                uv_size,
                ..quad(bounds, depth, [1.0; 3], alpha)
            }],
        }
    }

    pub(crate) fn panel(&self, bounds: RectPx, alpha: f32, depth: f32) -> TexturedDraw<'_> {
        TexturedDraw {
            texture: &self.panel,
            instances: vec![quad(bounds, depth, [1.0; 3], alpha)],
        }
    }

    pub(crate) fn buttons(
        &self,
        buttons: impl IntoIterator<Item = (RectPx, ButtonTone, [f32; 3], f32)>,
        depth: f32,
    ) -> TexturedDraw<'_> {
        let instances = buttons
            .into_iter()
            .flat_map(|(bounds, tone, tint, alpha)| {
                let end = (bounds.h * 60 / 106).clamp(1, (bounds.w / 2).max(1));
                let middle = (bounds.w - end * 2).max(0);
                let halves = [
                    RectPx::new(bounds.x, bounds.y, end, bounds.h),
                    RectPx::new(bounds.x + end, bounds.y, middle, bounds.h),
                    RectPx::new(bounds.x + end + middle, bounds.y, end, bounds.h),
                ];
                let y = match tone {
                    ButtonTone::Primary => 0.0,
                    ButtonTone::Secondary => 0.5,
                };
                [(0, 60), (60, 576), (636, 60)].into_iter().zip(halves).map(
                    move |((x, w), rect)| SpriteInstance {
                        uv_origin: [x as f32 / 696.0, y],
                        uv_size: [w as f32 / 696.0, 0.5],
                        ..quad(rect, depth, tint, alpha)
                    },
                )
            })
            .collect();
        TexturedDraw {
            texture: &self.buttons,
            instances,
        }
    }
}

pub(crate) fn quad(bounds: RectPx, depth: f32, tint: [f32; 3], alpha: f32) -> SpriteInstance {
    SpriteInstance {
        position: [bounds.x as f32, bounds.y as f32],
        size: [bounds.w.max(0) as f32, bounds.h.max(0) as f32],
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        depth,
        tint,
        alpha,
        ..Default::default()
    }
}

fn button_atlas(gpu: &GpuContext, batch: &BatchRenderer) -> Result<BatchTexture> {
    let parts: [[&[u8]; 3]; 2] = [
        [
            art!("primary-left.png"),
            art!("primary-middle.png"),
            art!("primary-right.png"),
        ],
        [
            art!("secondary-left.png"),
            art!("secondary-middle.png"),
            art!("secondary-right.png"),
        ],
    ];
    let mut pixels = vec![0u8; 696 * 212 * 4];
    for (tone, row) in parts.into_iter().enumerate() {
        for (bytes, (x, w)) in row.into_iter().zip([(0, 60), (60, 576), (636, 60)]) {
            let image = PictureFrames::decode(bytes)?;
            ensure!(
                image.width as usize == w && image.height == 106,
                "invalid headquarters button slice"
            );
            let rgba = image
                .frames
                .first()
                .context("empty headquarters button slice")?;
            for (line, scan) in rgba.chunks_exact(w * 4).enumerate() {
                let offset = ((tone * 106 + line) * 696 + x) * 4;
                pixels[offset..offset + w * 4].copy_from_slice(scan);
            }
        }
    }
    Ok(batch.create_texture(gpu, &pixels, 696, 212))
}
