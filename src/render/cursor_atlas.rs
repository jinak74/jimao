use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CursorId {
    Default,
    Select,
    Move,
    NoMove,
    Attack,

    AttackOutOfRange,
    AttackMove,

    GuardArea,
    Deploy,
    NoDeploy,

    ScrollN,
    ScrollNE,
    ScrollE,
    ScrollSE,
    ScrollS,
    ScrollSW,
    ScrollW,
    ScrollNW,

    NoMoveN,
    NoMoveNE,
    NoMoveE,
    NoMoveSE,
    NoMoveS,
    NoMoveSW,
    NoMoveW,
    NoMoveNW,
    MinimapMove,

    DefaultMini,

    MinimapNoMove,

    MinimapAttack,
    MinimapNoEnter,

    MinimapGuardArea,

    MinimapEnter,

    NukeMini,
    LightningStormMini,
    SpyPlaneMini,
    PsychicRevealMini,

    ParadropMini,
    PsychicDominatorMini,
    Enter,
    NoEnter,
    EngineerRepair,
    TogglePower,
    NoTogglePower,

    Pan,

    PanN,
    PanNE,
    PanE,
    PanSE,
    PanS,
    PanSW,
    PanW,
    PanNW,

    Sell,
    SellUnit,
    NoSell,
    Repair,
    NoRepair,

    DesolatorDeploy,
    GIDeploy,
    Crush,
    Tote,
    IvanBomb,
    Detonate,
    Demolish,
    Disarm,

    Disguise,
    SpyTech,
    SpyPower,

    MindControl,
    NoMindControl,
    RemoveSquid,
    InfantryAbsorb,

    Nuke,
    Chronosphere,
    IronCurtain,
    LightningStorm,
    Paradrop,
    ForceShield,
    NoForceShield,
    GeneticMutator,
    AirStrike,
    PsychicDominator,
    PsychicReveal,
    SpyPlane,
    Beacon,

    Ares {
        index: u16,
        mini: bool,
    },
}

pub(crate) struct SoftwareCursor {
    pub(crate) sequences: HashMap<CursorId, SoftwareCursorSequence>,

    planning_badges: [Option<PlanningBadge>; 2],

    ares: bool,

    art: MouseArt,

    art_id: u64,
}

pub(crate) struct PlanningBadge {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) rgba: Vec<u8>,
}

impl SoftwareCursor {

    pub(crate) fn planning_badge(&self, frame: usize) -> Option<&PlanningBadge> {
        self.planning_badges.get(frame.checked_sub(433)?)?.as_ref()
    }

    pub(crate) fn planning_arrow(&self) -> (CursorId, usize) {
        if self.ares {
            return (CursorId::DefaultMini, 0);
        }
        (CursorId::Default, 1)
    }

    pub(crate) fn art_id(&self) -> u64 {
        self.art_id
    }

    pub(crate) fn os_image(&self, id: CursorId, frame: usize, scale: f32) -> Option<OsCursorImage> {
        let sequence = self.get(id)?;
        let shp_frame = sequence.frames.get(frame)?.shp_frame;
        self.art.os_image(shp_frame, sequence.hotspot, scale)
    }

    pub(crate) fn get(&self, id: CursorId) -> Option<&SoftwareCursorSequence> {
        if self.ares {
            return ares::lookup(&self.sequences, id);
        }
        self.sequences
            .get(&id)
            .or_else(|| self.sequences.get(&CursorId::Default))
    }
}

#[derive(Clone)]
pub(crate) struct SoftwareCursorFrame {

    shp_frame: usize,
    pub(crate) texture: BatchTexture,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

pub(crate) struct SoftwareCursorSequence {
    pub(crate) frames: Vec<SoftwareCursorFrame>,
    pub(crate) interval_ms: u64,
    pub(crate) hotspot: [f32; 2],
}

pub(crate) struct OsCursorImage {

    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) hotspot: (u16, u16),
}

fn next_art_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::picture_file::PictureFrames;
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::shell_ui_style_assets::{decode_ui_shp, ui_art_candidates};
use image::RgbaImage;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy)]
enum CursorHotspot {

    TopLeft,

    CenterTop,

    RightTop,

    RightMiddle,

    RightBottom,

    CenterBottom,

    LeftBottom,

    LeftMiddle,

    CenterMiddle,
}

pub(crate) const CURSOR_TIMER_UNIT_MS: u64 = 16;

pub(crate) const ANIM_RATE_UNITS: u64 = 4;
const ANIM_INTERVAL_MS: u64 = ANIM_RATE_UNITS * CURSOR_TIMER_UNIT_MS;

const CURSOR_DEFS: &[(CursorId, usize, usize, u64, CursorHotspot)] = &[

    (CursorId::Default, 0, 2, 0, CursorHotspot::TopLeft),
    (
        CursorId::Select,
        18,
        13,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::Move,
        31,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::NoMove, 41, 1, 0, CursorHotspot::CenterMiddle),
    (
        CursorId::Attack,
        53,
        5,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::AttackOutOfRange,
        58,
        5,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::AttackMove,
        404,
        9,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::GuardArea,
        68,
        5,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::Deploy,
        110,
        9,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::NoDeploy, 119, 1, 0, CursorHotspot::CenterMiddle),

    (
        CursorId::MinimapMove,
        42,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::MinimapNoMove,
        52,
        1,
        0,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::MinimapAttack,
        63,
        5,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::MinimapNoEnter,
        63,
        1,
        0,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::MinimapGuardArea,
        73,
        5,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::MinimapEnter,
        100,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::NukeMini,
        513,
        1,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::LightningStormMini,
        514,
        1,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::SpyPlaneMini,
        512,
        1,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::PsychicRevealMini,
        515,
        1,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::ParadropMini,
        516,
        1,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::PsychicDominatorMini,
        516,
        1,
        0,
        CursorHotspot::CenterMiddle,
    ),

    (CursorId::DefaultMini, 1, 1, 0, CursorHotspot::TopLeft),
    (
        CursorId::Enter,
        89,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::NoEnter, 99, 1, 0, CursorHotspot::CenterMiddle),
    (
        CursorId::EngineerRepair,
        170,
        20,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::TogglePower,
        339,
        6,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::NoTogglePower,
        384,
        1,
        0,
        CursorHotspot::CenterMiddle,
    ),

    (CursorId::ScrollN, 2, 1, 0, CursorHotspot::CenterTop),
    (CursorId::ScrollNE, 3, 1, 0, CursorHotspot::RightTop),
    (CursorId::ScrollE, 4, 1, 0, CursorHotspot::RightMiddle),
    (CursorId::ScrollSE, 5, 1, 0, CursorHotspot::RightBottom),
    (CursorId::ScrollS, 6, 1, 0, CursorHotspot::CenterBottom),
    (CursorId::ScrollSW, 7, 1, 0, CursorHotspot::LeftBottom),
    (CursorId::ScrollW, 8, 1, 0, CursorHotspot::LeftMiddle),
    (CursorId::ScrollNW, 9, 1, 0, CursorHotspot::TopLeft),

    (CursorId::NoMoveN, 10, 1, 0, CursorHotspot::CenterTop),
    (CursorId::NoMoveNE, 11, 1, 0, CursorHotspot::RightTop),
    (CursorId::NoMoveE, 12, 1, 0, CursorHotspot::RightMiddle),
    (CursorId::NoMoveSE, 13, 1, 0, CursorHotspot::RightBottom),
    (CursorId::NoMoveS, 14, 1, 0, CursorHotspot::CenterBottom),
    (CursorId::NoMoveSW, 15, 1, 0, CursorHotspot::LeftBottom),
    (CursorId::NoMoveW, 16, 1, 0, CursorHotspot::LeftMiddle),
    (CursorId::NoMoveNW, 17, 1, 0, CursorHotspot::TopLeft),

    (CursorId::Pan, 385, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanN, 386, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanNE, 387, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanE, 388, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanSE, 389, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanS, 390, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanSW, 391, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanW, 392, 1, 0, CursorHotspot::CenterMiddle),
    (CursorId::PanNW, 393, 1, 0, CursorHotspot::CenterMiddle),

    (
        CursorId::Sell,
        129,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::SellUnit,
        139,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::NoSell, 149, 1, 0, CursorHotspot::CenterMiddle),
    (
        CursorId::Repair,
        150,
        20,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::NoRepair, 190, 1, 0, CursorHotspot::CenterMiddle),

    (
        CursorId::DesolatorDeploy,
        78,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::GIDeploy, 239, 10, 0, CursorHotspot::CenterMiddle),
    (CursorId::Crush, 219, 5, 0, CursorHotspot::CenterMiddle),

    (CursorId::Tote, 329, 10, 0, CursorHotspot::CenterMiddle),

    (CursorId::IvanBomb, 204, 5, 0, CursorHotspot::CenterMiddle),
    (CursorId::Detonate, 299, 10, 0, CursorHotspot::CenterMiddle),
    (
        CursorId::Demolish,
        309,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::Disarm, 369, 15, 0, CursorHotspot::CenterMiddle),

    (CursorId::Disguise, 199, 5, 0, CursorHotspot::CenterMiddle),
    (CursorId::SpyTech, 224, 5, 0, CursorHotspot::CenterMiddle),
    (CursorId::SpyPower, 229, 5, 0, CursorHotspot::CenterMiddle),

    (
        CursorId::MindControl,
        209,
        5,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::NoMindControl,
        431,
        1,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::RemoveSquid,
        214,
        5,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::InfantryAbsorb,
        422,
        9,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::Nuke,
        319,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),

    (
        CursorId::Chronosphere,
        357,
        12,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::IronCurtain,
        346,
        5,
        0,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::LightningStorm,
        279,
        20,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (CursorId::Paradrop, 259, 10, 0, CursorHotspot::CenterMiddle),
    (
        CursorId::ForceShield,
        450,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::NoForceShield,
        460,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::GeneticMutator,
        470,
        10,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::AirStrike,
        480,
        8,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::PsychicDominator,
        488,
        8,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::PsychicReveal,
        496,
        8,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::SpyPlane,
        504,
        8,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
    (
        CursorId::Beacon,
        435,
        15,
        ANIM_INTERVAL_MS,
        CursorHotspot::CenterMiddle,
    ),
];

fn load_mouse_shape(
    asset_manager: &AssetManager,
    sizes: crate::render::interface_picture::PictureSizes<'_>,
) -> Option<MouseArt> {

    let shp = if asset_manager.mod_dir().is_some() {
        ui_art_candidates(asset_manager, "mouse.sha").find_map(|asset| {
            let shp = decode_ui_shp(asset.bytes).ok()?;
            if shp.frames.is_empty() {
                return None;
            }
            log::debug!("Mouse cursor shape resolved from {}", asset.source);
            Some(shp)
        })
    } else if let Some(load) = asset_manager.load_file_from_mix("mouse.sha") {
        ShpFile::from_bytes(&load.bytes).ok()
    } else {
        asset_manager
            .get_ref("mouse.sha")
            .and_then(|bytes| ShpFile::from_bytes(bytes).ok())
    }
    .filter(|shp| !shp.frames.is_empty());

    let picture = crate::render::interface_picture::find(
        "mouse.sha",
        shp.as_ref()
            .map(crate::render::interface_picture::ArtShape::of_shp),
        sizes,
        false,
        |name| asset_manager.get_ref(name),
    );
    if let Some(found) = picture {
        return Some(MouseArt {
            canvas: found.canvas,
            frames: found.picture.frames.len(),
            pixels: MousePixels::Picture {
                picture: found.picture,
                scale: found.scale,
            },
        });
    }
    let shp = shp?;

    let palette = ui_art_candidates(asset_manager, "mousepal.pal")
        .find_map(|asset| Palette::from_bytes(asset.bytes).ok())?;
    maybe_export_mouse_sheet(&shp, &palette);
    Some(MouseArt {
        canvas: [u32::from(shp.width), u32::from(shp.height)],
        frames: shp.frames.len(),
        pixels: MousePixels::Shp { shp, palette },
    })
}

pub(crate) struct MouseArt {
    canvas: [u32; 2],
    frames: usize,
    pixels: MousePixels,
}

enum MousePixels {

    Shp { shp: ShpFile, palette: Palette },

    Picture { picture: PictureFrames, scale: u32 },
}

impl MouseArt {
    fn canvas(&self) -> (u32, u32) {
        (self.canvas[0], self.canvas[1])
    }

    fn canvas_words(&self) -> (u16, u16) {
        let word = |side: u32| u16::try_from(side).unwrap_or(u16::MAX);
        (word(self.canvas[0]), word(self.canvas[1]))
    }

    fn texture(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        frame: usize,
    ) -> Option<BatchTexture> {
        match &self.pixels {
            MousePixels::Shp { shp, palette } => {
                let rgba = frame_to_canvas_rgba(shp, frame, palette).ok()?;
                let (width, height) = self.canvas();
                Some(batch.create_texture(gpu, &rgba, width, height))
            }
            MousePixels::Picture { picture, .. } => {
                let rgba =
                    bleed_into_holes(picture.frames.get(frame)?, picture.width, picture.height);
                let (_, texture) = batch.create_updatable_texture(
                    &gpu.device,
                    &gpu.queue,
                    &rgba,
                    picture.width,
                    picture.height,
                    wgpu::FilterMode::Linear,
                );
                Some(texture)
            }
        }
    }

    fn badge(&self, frame: usize) -> Option<PlanningBadge> {
        let (width, height) = self.canvas();
        let rgba = match &self.pixels {
            MousePixels::Shp { shp, palette } => frame_to_canvas_rgba(shp, frame, palette).ok()?,
            MousePixels::Picture { picture, scale } => {
                picture.shrunk_region(frame, *scale, [width, height])?
            }
        };
        Some(PlanningBadge {
            width: width as i32,
            height: height as i32,
            rgba,
        })
    }

    fn os_image(&self, frame: usize, hotspot: [f32; 2], scale: f32) -> Option<OsCursorImage> {
        let canvas = self.canvas();
        let drawn = drawn_size(canvas, scale);
        let pixels = match &self.pixels {
            MousePixels::Shp { shp, palette } => {
                let rgba = frame_to_canvas_rgba(shp, frame, palette).ok()?;
                nearest_resample(&rgba, canvas, scale)
            }
            MousePixels::Picture { picture, .. } => smooth_resample(
                picture.frames.get(frame)?,
                (picture.width, picture.height),
                drawn,
            ),
        };
        Some(os_cursor_image(&pixels, drawn, hotspot, scale))
    }
}

pub(crate) fn build_software_cursor(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    asset_manager: &AssetManager,
    sizes: crate::render::interface_picture::PictureSizes<'_>,
) -> Option<SoftwareCursor> {
    let art = load_mouse_shape(asset_manager, sizes)?;

    let mut sequences: HashMap<CursorId, SoftwareCursorSequence> = HashMap::with_capacity(CURSOR_DEFS.len());
    for &(id, start, count, interval_ms, hotspot) in CURSOR_DEFS {
        if let Some(seq) =
            build_cursor_sequence(gpu, batch, &art, start, count, interval_ms, hotspot)
        {
            sequences.insert(id, seq);
        } else if id == CursorId::Default {

            return None;
        }

    }
    let planning_badges = [433, 434].map(|frame| art.badge(frame));
    Some(SoftwareCursor {
        sequences,
        planning_badges,
        ares: false,
        art,
        art_id: next_art_id(),
    })
}

pub(crate) use ares::{build_ares_software_cursor, vanilla_row};

#[path = "cursor_atlas_ares.rs"]
mod ares;

fn build_cursor_sequence(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    art: &MouseArt,
    start: usize,
    count: usize,
    interval_ms: u64,
    hotspot: CursorHotspot,
) -> Option<SoftwareCursorSequence> {
    let mut frames = Vec::with_capacity(count);
    for frame_idx in start..start + count {
        if let Some(frame) = build_cursor_frame(gpu, batch, art, frame_idx) {
            frames.push(frame);
        }
    }
    if frames.is_empty() {
        return None;
    }
    Some(SoftwareCursorSequence {
        frames,
        interval_ms,
        hotspot: resolve_hotspot(hotspot, art),
    })
}

fn resolve_hotspot(hotspot: CursorHotspot, art: &MouseArt) -> [f32; 2] {
    let (width, height) = art.canvas_words();
    hotspot_offset(hotspot, width, height)
}

fn hotspot_offset(hotspot: CursorHotspot, width: u16, height: u16) -> [f32; 2] {
    let w = width as f32;
    let h = height as f32;
    let half_w = (width / 2) as f32;
    let half_h = (height / 2) as f32;
    match hotspot {
        CursorHotspot::TopLeft => [0.0, 0.0],
        CursorHotspot::CenterTop => [half_w, 0.0],
        CursorHotspot::RightTop => [w, 0.0],
        CursorHotspot::RightMiddle => [w, half_h],
        CursorHotspot::RightBottom => [w, h],
        CursorHotspot::CenterBottom => [half_w, h],
        CursorHotspot::LeftBottom => [0.0, h],
        CursorHotspot::LeftMiddle => [0.0, half_h],
        CursorHotspot::CenterMiddle => [half_w, half_h],
    }
}

fn build_cursor_frame(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    art: &MouseArt,
    frame_idx: usize,
) -> Option<SoftwareCursorFrame> {
    if frame_idx >= art.frames {
        return None;
    }
    let texture = art.texture(gpu, batch, frame_idx)?;
    Some(SoftwareCursorFrame {
        shp_frame: frame_idx,
        texture,
        width: art.canvas[0] as f32,
        height: art.canvas[1] as f32,
    })
}

fn maybe_export_mouse_sheet(shp: &ShpFile, palette: &Palette) {
    let enabled = std::env::var("RA2_DEBUG_MOUSE_CURSOR_SHEET")
        .ok()
        .map(|v| {
            let v = v.trim().to_ascii_lowercase();
            v == "1" || v == "true" || v == "yes" || v == "on"
        })
        .unwrap_or(false);
    if !enabled {
        return;
    }

    let max_frames = shp.frames.len();
    let cols = 10u32;
    let rows = (max_frames as u32).div_ceil(cols);
    let cell_w = shp.width as u32;
    let cell_h = shp.height as u32;
    let sheet_w = cols * cell_w;
    let sheet_h = rows * cell_h;
    let mut rgba = vec![0u8; (sheet_w * sheet_h * 4) as usize];
    fill_checkerboard(&mut rgba, sheet_w, sheet_h);

    for frame_idx in 0..max_frames {
        let Ok(frame_rgba) = frame_to_canvas_rgba(shp, frame_idx, palette) else {
            continue;
        };
        let col = (frame_idx as u32) % cols;
        let row = (frame_idx as u32) / cols;
        let dst_x = col * cell_w;
        let dst_y = row * cell_h;
        blit_rgba(
            &mut rgba,
            sheet_w,
            &frame_rgba,
            cell_w,
            cell_h,
            dst_x,
            dst_y,
        );
        draw_cell_border(&mut rgba, sheet_w, sheet_h, dst_x, dst_y, cell_w, cell_h);
    }

    if let Some(img) = RgbaImage::from_raw(sheet_w, sheet_h, rgba) {
        let _ = img.save(Path::new("debug_mouse_cursor_sheet.png"));
        log::info!(
            "Saved debug_mouse_cursor_sheet.png ({} frames, {}x{})",
            max_frames,
            sheet_w,
            sheet_h
        );
    }
}

fn fill_checkerboard(dst: &mut [u8], width: u32, height: u32) {
    for y in 0..height {
        for x in 0..width {
            let light = ((x / 4) + (y / 4)) % 2 == 0;
            let value = if light { 54 } else { 32 };
            let idx = ((y * width + x) * 4) as usize;
            dst[idx] = value;
            dst[idx + 1] = value;
            dst[idx + 2] = value;
            dst[idx + 3] = 255;
        }
    }
}

fn draw_cell_border(
    dst: &mut [u8],
    dst_width: u32,
    dst_height: u32,
    dst_x: u32,
    dst_y: u32,
    cell_w: u32,
    cell_h: u32,
) {
    let max_x = (dst_x + cell_w).min(dst_width);
    let max_y = (dst_y + cell_h).min(dst_height);
    for x in dst_x..max_x {
        set_rgba(dst, dst_width, x, dst_y, [255, 0, 255, 255]);
        if max_y > 0 {
            set_rgba(dst, dst_width, x, max_y - 1, [255, 0, 255, 255]);
        }
    }
    for y in dst_y..max_y {
        set_rgba(dst, dst_width, dst_x, y, [255, 0, 255, 255]);
        if max_x > 0 {
            set_rgba(dst, dst_width, max_x - 1, y, [255, 0, 255, 255]);
        }
    }
}

fn set_rgba(dst: &mut [u8], dst_width: u32, x: u32, y: u32, rgba: [u8; 4]) {
    let idx = ((y * dst_width + x) * 4) as usize;
    if idx + 3 >= dst.len() {
        return;
    }
    dst[idx..idx + 4].copy_from_slice(&rgba);
}

fn blit_contained_rows(
    dst: &mut [u8],
    dst_width: u32,
    src: &[u8],
    src_width: u32,
    src_height: u32,
    dst_x: u32,
    dst_y: u32,
) -> bool {
    let sw = src_width as usize;
    let sh = src_height as usize;
    if sw == 0 || sh == 0 {
        return true;
    }
    let dw = dst_width as usize;
    let dx = dst_x as usize;
    let dy = dst_y as usize;
    let Some(row_bytes) = sw.checked_mul(4) else {
        return false;
    };
    let Some(src_bytes) = sh.checked_mul(row_bytes) else {
        return false;
    };
    if src_bytes > src.len() {
        return false;
    }
    let Some(right) = dx.checked_add(sw) else {
        return false;
    };
    if right > dw {
        return false;
    }
    let Some(last_y) = dy.checked_add(sh - 1) else {
        return false;
    };
    let Some(last_x) = dx.checked_add(sw - 1) else {
        return false;
    };
    let Some(end) = last_y
        .checked_mul(dw)
        .and_then(|cells| cells.checked_add(last_x))
        .and_then(|cell| cell.checked_mul(4))
        .and_then(|offset| offset.checked_add(4))
    else {
        return false;
    };
    if end > dst.len() {
        return false;
    }
    for y in 0..sh {
        let from = y * row_bytes;
        let to = ((dy + y) * dw + dx) * 4;
        dst[to..to + row_bytes].copy_from_slice(&src[from..from + row_bytes]);
    }
    true
}

fn blit_rgba(
    dst: &mut [u8],
    dst_width: u32,
    src: &[u8],
    src_width: u32,
    src_height: u32,
    dst_x: u32,
    dst_y: u32,
) {
    if blit_contained_rows(dst, dst_width, src, src_width, src_height, dst_x, dst_y) {
        return;
    }
    for y in 0..src_height {
        for x in 0..src_width {
            let src_i = ((y * src_width + x) * 4) as usize;
            let dst_i = (((dst_y + y) * dst_width + (dst_x + x)) * 4) as usize;
            if src_i + 3 >= src.len() || dst_i + 3 >= dst.len() {
                continue;
            }
            dst[dst_i..dst_i + 4].copy_from_slice(&src[src_i..src_i + 4]);
        }
    }
}

fn frame_to_canvas_rgba(shp: &ShpFile, frame_idx: usize, palette: &Palette) -> Result<Vec<u8>, ()> {
    let frame = shp.frames.get(frame_idx).ok_or(())?;
    let frame_rgba = shp.frame_to_rgba(frame_idx, palette).map_err(|_| ())?;
    let canvas_w = shp.width as u32;
    let canvas_h = shp.height as u32;
    let mut canvas = vec![0u8; (canvas_w * canvas_h * 4) as usize];
    blit_rgba(
        &mut canvas,
        canvas_w,
        &frame_rgba,
        frame.frame_width as u32,
        frame.frame_height as u32,
        frame.frame_x as u32,
        frame.frame_y as u32,
    );
    Ok(canvas)
}

fn drawn_size(size: (u32, u32), scale: f32) -> (u32, u32) {
    let drawn = |length: u32| ((length as f32 * scale).round() as u32).max(1);
    (drawn(size.0), drawn(size.1))
}

fn os_cursor_image(
    drawn_rgba: &[u8],
    drawn: (u32, u32),
    hotspot: [f32; 2],
    scale: f32,
) -> OsCursorImage {
    let (drawn_width, drawn_height) = drawn;
    let hotspot = hotspot.map(|offset| (offset * scale).round() as u32);
    let width = drawn_width.max(hotspot[0] + 1);
    let height = drawn_height.max(hotspot[1] + 1);
    let mut rgba = vec![0; (width * height * 4) as usize];
    let row = (drawn_width * 4) as usize;
    for y in 0..drawn_height {
        let from = y as usize * row;
        let to = ((y * width) * 4) as usize;
        rgba[to..to + row].copy_from_slice(&drawn_rgba[from..from + row]);
    }
    OsCursorImage {
        rgba,
        width: width as u16,
        height: height as u16,
        hotspot: (hotspot[0] as u16, hotspot[1] as u16),
    }
}

fn nearest_resample(canvas: &[u8], size: (u32, u32), scale: f32) -> Vec<u8> {
    let drawn = drawn_size(size, scale);
    let source = |pixel: u32, length: u32| (((pixel as f32 + 0.5) / scale) as u32).min(length - 1);
    let columns: Vec<u32> = (0..drawn.0).map(|x| source(x, size.0)).collect();
    let mut rgba = vec![0u8; (drawn.0 as usize) * (drawn.1 as usize) * 4];
    let mut cursor = 0usize;
    for y in 0..drawn.1 {
        let row = source(y, size.1) * size.0;
        for &column in &columns {
            let at = ((row + column) * 4) as usize;
            rgba[cursor..cursor + 4].copy_from_slice(&canvas[at..at + 4]);
            cursor += 4;
        }
    }
    rgba
}

fn smooth_resample(source: &[u8], size: (u32, u32), drawn: (u32, u32)) -> Vec<u8> {
    let columns = AxisWeights::of(size.0, drawn.0);
    let rows = AxisWeights::of(size.1, drawn.1);
    let mut rgba = Vec::with_capacity((drawn.0 * drawn.1 * 4) as usize);
    for y in 0..drawn.1 {
        let row = rows.span(y);
        for x in 0..drawn.0 {
            let column = columns.span(x);
            let (mut colour, mut alpha) = ([0.0f32; 3], 0.0f32);
            for &(y, wy) in row {
                for &(x, wx) in column {
                    let at = ((y * size.0 + x) * 4) as usize;
                    let weight = wx * wy * f32::from(source[at + 3]);
                    alpha += weight;
                    for channel in 0..3 {
                        colour[channel] += weight * f32::from(source[at + channel]);
                    }
                }
            }
            let byte = |value: f32| value.round().clamp(0.0, 255.0) as u8;
            if alpha > 0.0 {
                rgba.extend_from_slice(&colour.map(|sum| byte(sum / alpha)));
            } else {
                rgba.extend_from_slice(&[0; 3]);
            }
            rgba.push(byte(alpha));
        }
    }
    rgba
}

struct AxisWeights {
    samples: Vec<(u32, f32)>,
    starts: Vec<usize>,
}

impl AxisWeights {
    fn of(length: u32, drawn: u32) -> Self {
        let ratio = length as f32 / drawn as f32;
        let mut samples = Vec::new();
        let mut starts = Vec::with_capacity(drawn as usize + 1);
        starts.push(0);
        for pixel in 0..drawn {
            if ratio >= 1.0 {
                let (start, end) = (pixel as f32 * ratio, (pixel + 1) as f32 * ratio);
                for source in start.floor() as u32..(end.ceil() as u32).min(length) {
                    let lo = start.max(source as f32);
                    let hi = end.min(source as f32 + 1.0);
                    if hi > lo {
                        samples.push((source, (hi - lo) / ratio));
                    }
                }
            } else {
                let centre = ((pixel as f32 + 0.5) * ratio - 0.5).clamp(0.0, (length - 1) as f32);
                let left = centre.floor() as u32;
                let t = centre - left as f32;
                samples.push((left, 1.0 - t));
                samples.push(((left + 1).min(length - 1), t));
            }
            starts.push(samples.len());
        }
        Self { samples, starts }
    }

    fn span(&self, pixel: u32) -> &[(u32, f32)] {
        let start = self.starts[pixel as usize];
        let end = self.starts[pixel as usize + 1];
        &self.samples[start..end]
    }
}

fn bleed_into_holes(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            if rgba[at + 3] != 0 {
                continue;
            }
            let (mut count, mut sum) = (0u32, [0u32; 3]);
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let near = ((ny * width + nx) * 4) as usize;
                    if rgba[near + 3] != 0 {
                        count += 1;
                        for channel in 0..3 {
                            sum[channel] += u32::from(rgba[near + channel]);
                        }
                    }
                }
            }
            if count > 0 {
                for channel in 0..3 {
                    out[at + channel] = ((sum[channel] + count / 2) / count) as u8;
                }
            }
        }
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn an_os_cursor_image_holds_its_far_edge_hotspot_and_keeps_hard_pixels() {
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        let canvas = [RED, BLUE].concat();
        let image = os_cursor_image(
            &nearest_resample(&canvas, (2, 1), 2.0),
            drawn_size((2, 1), 2.0),
            hotspot_offset(CursorHotspot::RightBottom, 2, 1),
            2.0,
        );
        assert_eq!((image.width, image.height, image.hotspot), (5, 3, (4, 2)));
        let row = |y: usize| &image.rgba[y * 20..y * 20 + 20];
        assert_eq!(row(0), [RED, RED, BLUE, BLUE, [0; 4]].concat());
        assert_eq!(row(1), row(0));
        assert_eq!(row(2), [0; 20], "the hotspot's added row stays transparent");
        let (width, height, (x, y)) = (image.width, image.height, image.hotspot);
        assert!(winit::window::CustomCursor::from_rgba(image.rgba, width, height, x, y).is_ok());
    }

    fn two_frame_picture() -> PictureFrames {
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        let row = |left: [u8; 4], right: [u8; 4]| [left, left, right, right].concat();
        PictureFrames {
            width: 4,
            height: 2,
            frames: vec![
                [row(RED, RED), row(RED, RED)].concat(),
                [row(RED, BLUE), row(RED, BLUE)].concat(),
            ],
        }
    }

    #[test]
    fn a_picture_cursor_image_resamples_its_frame_to_the_shp_size() {
        let art = MouseArt {
            canvas: [2, 1],
            frames: 2,
            pixels: MousePixels::Picture {
                picture: two_frame_picture(),
                scale: 2,
            },
        };
        let hotspot = hotspot_offset(CursorHotspot::RightBottom, 2, 1);
        let at = |image: &OsCursorImage, x: u32| {
            let at = (x * 4) as usize;
            [0, 1, 2, 3].map(|channel| image.rgba[at + channel])
        };

        let image = art.os_image(1, hotspot, 1.0).unwrap();
        assert_eq!((image.width, image.height, image.hotspot), (3, 2, (2, 1)));
        assert_eq!(
            (at(&image, 0), at(&image, 1)),
            ([255, 0, 0, 255], [0, 0, 255, 255])
        );

        let image = art.os_image(1, hotspot, 3.0).unwrap();
        assert_eq!((image.width, image.height, image.hotspot), (7, 4, (6, 3)));
        assert_eq!(at(&image, 0), [255, 0, 0, 255]);
        let seam = at(&image, 3);
        assert!(seam[0] > 0 && seam[2] > 0 && seam[3] == 255, "{seam:?}");
        assert_eq!(at(&image, 5), [0, 0, 255, 255]);
        assert_eq!(
            at(&art.os_image(0, hotspot, 3.0).unwrap(), 5),
            [255, 0, 0, 255]
        );
    }

    fn row(id: CursorId) -> (usize, usize, u64) {
        CURSOR_DEFS
            .iter()
            .find(|(row_id, ..)| *row_id == id)
            .map(|&(_, start, count, interval, _)| (start, count, interval))
            .expect("cursor row")
    }

    #[test]
    fn common_gameplay_cursors_carry_the_retail_range_and_rate() {
        assert_eq!(row(CursorId::Select), (18, 13, 64));
        assert_eq!(row(CursorId::Move), (31, 10, 64));
        assert_eq!(row(CursorId::Attack), (53, 5, 64));
        assert_eq!(row(CursorId::AttackOutOfRange), (58, 5, 64));
        assert_eq!(row(CursorId::AttackMove), (404, 9, 64));
    }

    #[test]
    fn hotspot_sentinels_decode_to_truncating_centre_and_full_far_edge() {
        assert_eq!(
            hotspot_offset(CursorHotspot::CenterMiddle, 88, 68),
            [44.0, 34.0]
        );
        assert_eq!(
            hotspot_offset(CursorHotspot::RightBottom, 88, 68),
            [88.0, 68.0]
        );
        assert_eq!(hotspot_offset(CursorHotspot::RightTop, 88, 68), [88.0, 0.0]);
        assert_eq!(
            hotspot_offset(CursorHotspot::LeftMiddle, 88, 68),
            [0.0, 34.0]
        );
        assert_eq!(hotspot_offset(CursorHotspot::TopLeft, 88, 68), [0.0, 0.0]);

        assert_eq!(
            hotspot_offset(CursorHotspot::CenterMiddle, 7, 7),
            [3.0, 3.0]
        );
        assert_eq!(hotspot_offset(CursorHotspot::RightBottom, 7, 7), [7.0, 7.0]);
    }

    #[test]
    fn radar_default_cursor_is_row_zero_mini_set() {
        assert_eq!(row(CursorId::DefaultMini), (1, 1, 0));

        assert_eq!(row(CursorId::Default), (0, 2, 0));
    }

    #[test]
    fn superweapon_mini_sets_are_the_targeting_rows_second_frame_sets() {
        assert_eq!(row(CursorId::NukeMini), (513, 1, ANIM_INTERVAL_MS));
        assert_eq!(
            row(CursorId::LightningStormMini),
            (514, 1, ANIM_INTERVAL_MS)
        );
        assert_eq!(row(CursorId::SpyPlaneMini), (512, 1, ANIM_INTERVAL_MS));
        assert_eq!(row(CursorId::PsychicRevealMini), (515, 1, ANIM_INTERVAL_MS));
        assert_eq!(row(CursorId::ParadropMini), (516, 1, 0));
        assert_eq!(row(CursorId::PsychicDominatorMini), (516, 1, 0));
    }

}
