use std::borrow::Cow;

use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::chrome_atlas::ChromeAtlasEntry;
use crate::render::main_menu_shell_chrome::{
    ListScrollArt, MainMenuShellChromeAtlas, MainMenuShellChromeEntry,
};
use crate::render::shell_text::ShellTextDraw;
use crate::render::shell_text_reveal::PathAReveal;
use crate::render::skirmish_shell_chrome::SkirmishShellChromeEntry;
use crate::ui::shell::geom::{RectPx, RightPanelRects, ShellAlign, ShellScale};
use crate::ui::shell::slide::{ColumnDraw, PanelArt, panel_art_origin};
use jimao_gui::shell::list::{
    ListScrollPart, grip_tiles, scrollbar_arrow_origins, scrollbar_interior,
};

pub(crate) const WIDE_BACKDROP_DEPTH: f32 = 0.00099;
pub const PARENT_BACKGROUND_DEPTH: f32 = 0.00098;
pub const MOVIE_DEPTH: f32 = 0.00095;
pub const CHROME_DEPTH: f32 = 0.00085;

pub const DIALOG_BACKGROUND_DEPTH: f32 = 0.00084;

pub const STATIC_IMAGE_DEPTH: f32 = 0.00083;
pub const BUTTON_DEPTH: f32 = 0.00080;
pub const TEXT_DEPTH: f32 = 0.00070;

pub const CURSOR_DEPTH: f32 = 0.00001;

pub const SHELL_TEXT_RGB_ENABLED: [f32; 3] = [1.0, 1.0, 0.0];

pub const SHELL_TEXT_RGB_DISABLED: [f32; 3] = [0x48 as f32 / 255.0, 0.0, 0.0];

pub struct PaintLabel<'a> {
    pub text: Cow<'a, str>,
    pub rect: RectPx,
    pub align: ShellAlign,
    pub rgb: [f32; 3],

    pub path_a_reveal: Option<PathAReveal>,
}

fn entry_sprite(
    entry: ChromeAtlasEntry,
    x: f32,
    y: f32,
    size: [f32; 2],
    depth: f32,
) -> SpriteInstance {
    quad(
        [x, y],
        size,
        (entry.uv_origin, entry.uv_size),
        [1.0; 3],
        1.0,
        depth,
    )
}

pub fn quad(
    position: [f32; 2],
    size: [f32; 2],
    (uv_origin, uv_size): ([f32; 2], [f32; 2]),
    tint: [f32; 3],
    alpha: f32,
    depth: f32,
) -> SpriteInstance {
    SpriteInstance {
        position,
        size,
        uv_origin,
        uv_size,
        depth,
        tint,
        alpha,
        ..Default::default()
    }
}

const WIDE_LIST_SHADE: f32 = 0.5;

pub(crate) fn wide_list_shade(
    pixel: ChromeAtlasEntry,
    window: RectPx,
    depth: f32,
) -> SpriteInstance {
    let inside = RectPx::new(window.x + 1, window.y + 1, window.w - 1, window.h - 1);
    wide_shade(pixel, inside, WIDE_LIST_SHADE, depth)
}

pub(crate) fn wide_shade(
    pixel: ChromeAtlasEntry,
    rect: RectPx,
    alpha: f32,
    depth: f32,
) -> SpriteInstance {
    quad(
        [rect.x as f32, rect.y as f32],
        [rect.w as f32, rect.h as f32],
        (pixel.uv_origin, pixel.uv_size),
        [0.0; 3],
        alpha,
        depth,
    )
}

pub fn push_entry_sized(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    x: f32,
    y: f32,
    size: [f32; 2],
    depth: f32,
) {
    out.push(entry_sprite(entry, x, y, size, depth));
}

pub fn push_entry_sized_alpha(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    x: f32,
    y: f32,
    size: [f32; 2],
    depth: f32,
    alpha: f32,
) {
    out.push(SpriteInstance {
        alpha,
        ..entry_sprite(entry, x, y, size, depth)
    });
}

pub fn push_entry(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    rect: RectPx,
    depth: f32,
) {
    push_tinted_entry(out, entry, rect, [1.0, 1.0, 1.0], depth);
}

pub fn push_tinted_entry(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    rect: RectPx,
    tint: [f32; 3],
    depth: f32,
) {
    let (position, size) = (
        [rect.x as f32, rect.y as f32],
        [rect.w as f32, rect.h as f32],
    );
    out.push(quad(
        position,
        size,
        (entry.uv_origin, entry.uv_size),
        tint,
        1.0,
        depth,
    ));
}

pub fn push_entry_native(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    x: i32,
    y: i32,
    depth: f32,
) {
    push_entry_sized(out, entry, x as f32, y as f32, entry.pixel_size, depth);
}

pub fn push_entry_scaled(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    x: i32,
    y: i32,
    scale: ShellScale,
    depth: f32,
) {
    let [x, y] = scale.scale_point([x, y]);
    push_entry_grown(out, entry, x, y, scale, depth);
}

pub fn push_entry_grown(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    x: i32,
    y: i32,
    scale: ShellScale,
    depth: f32,
) {
    let [w, h] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
    push_entry_sized(
        out,
        entry,
        x as f32,
        y as f32,
        [w.round(), h.round()],
        depth,
    );
}

pub fn push_entry_crop(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    entry_origin: (i32, i32),
    rect: RectPx,
    depth: f32,
) {
    if let Some((rect, part)) = entry_crop(entry, entry_origin, rect) {
        push_entry(out, part, rect, depth);
    }
}

pub fn push_entry_crop_scaled(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    entry_origin: (i32, i32),
    rect: RectPx,
    scale: ShellScale,
    depth: f32,
) {
    if let Some((rect, part)) = entry_crop(entry, entry_origin, rect) {
        push_entry(out, part, scale.scale_rect(rect), depth);
    }
}

pub fn push_entry_window_crop(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    area: RectPx,
    rect: RectPx,
    depth: f32,
) {
    let (area_w, area_h) = (area.w.max(1), area.h.max(1));
    let left = rect.x.clamp(area.x, area.x + area_w);
    let top = rect.y.clamp(area.y, area.y + area_h);
    let right = (rect.x + rect.w).clamp(area.x, area.x + area_w);
    let bottom = (rect.y + rect.h).clamp(area.y, area.y + area_h);
    if right <= left || bottom <= top {
        return;
    }
    let u = |value: i32, span: i32| value as f32 / span as f32;
    let part = ChromeAtlasEntry {
        uv_origin: [
            entry.uv_origin[0] + u(left - area.x, area_w) * entry.uv_size[0],
            entry.uv_origin[1] + u(top - area.y, area_h) * entry.uv_size[1],
        ],
        uv_size: [
            u(right - left, area_w) * entry.uv_size[0],
            u(bottom - top, area_h) * entry.uv_size[1],
        ],
        ..entry
    };
    push_entry(
        out,
        part,
        RectPx::new(left, top, right - left, bottom - top),
        depth,
    );
}

fn entry_crop(
    entry: ChromeAtlasEntry,
    entry_origin: (i32, i32),
    rect: RectPx,
) -> Option<(RectPx, ChromeAtlasEntry)> {

    let left = rect.x.max(entry_origin.0);
    let top = rect.y.max(entry_origin.1);
    let right = (rect.x + rect.w).min(entry_origin.0 + entry.pixel_size[0] as i32);
    let bottom = (rect.y + rect.h).min(entry_origin.1 + entry.pixel_size[1] as i32);
    if right <= left || bottom <= top {
        return None;
    }
    let u_per_px = entry.uv_size[0] / entry.pixel_size[0];
    let v_per_px = entry.uv_size[1] / entry.pixel_size[1];
    let part = ChromeAtlasEntry {
        uv_origin: [
            entry.uv_origin[0] + (left - entry_origin.0) as f32 * u_per_px,
            entry.uv_origin[1] + (top - entry_origin.1) as f32 * v_per_px,
        ],
        uv_size: [
            (right - left) as f32 * u_per_px,
            (bottom - top) as f32 * v_per_px,
        ],
        ..entry
    };
    Some((RectPx::new(left, top, right - left, bottom - top), part))
}

pub fn push_entry_top_clipped(
    out: &mut Vec<SpriteInstance>,
    mut entry: ChromeAtlasEntry,
    rect: RectPx,
    scale_y: f32,
    depth: f32,
) {
    let src_h = entry.pixel_size[1].round();
    if rect.w <= 0 || rect.h <= 0 || src_h <= 0.0 {
        return;
    }
    let source_h = (rect.h as f32 / scale_y).min(src_h).max(1.0);
    entry.uv_size[1] *= source_h / src_h;
    push_entry(out, entry, rect, depth);
}

pub fn push_entry_wrapped_centered(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    rect: RectPx,
    scale: ShellScale,
    depth: f32,
) {
    let src_w = entry.pixel_size[0].round() as i32;
    let src_h = entry.pixel_size[1].round() as i32;
    if src_w <= 0 || src_h <= 0 {
        return;
    }
    let base = scale.base_rect(rect);
    let offset_x = ((src_w - base.w) / 2).max(0);
    let offset_y = ((src_h - base.h) / 2).max(0);
    let mut dy = 0;
    while dy < base.h {
        let sy = (offset_y + dy) % src_h;
        let h = (src_h - sy).min(base.h - dy);
        let mut dx = 0;
        while dx < base.w {
            let sx = (offset_x + dx) % src_w;
            let w = (src_w - sx).min(base.w - dx);
            let mut piece = entry;
            piece.uv_origin[0] += entry.uv_size[0] * sx as f32 / src_w as f32;
            piece.uv_origin[1] += entry.uv_size[1] * sy as f32 / src_h as f32;
            piece.uv_size[0] *= w as f32 / src_w as f32;
            piece.uv_size[1] *= h as f32 / src_h as f32;
            let piece_rect = scale.scale_rect(RectPx::new(base.x + dx, base.y + dy, w, h));
            push_entry(out, piece, piece_rect, depth);
            dx += w;
        }
        dy += h;
    }
}

pub fn push_entry_fitted(
    out: &mut Vec<SpriteInstance>,
    entry: ChromeAtlasEntry,
    rect: RectPx,
    scale: ShellScale,
    depth: f32,
) {
    let [art_w, art_h] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
    if art_w <= 0.0 || art_h <= 0.0 || rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let fit = (rect.w as f32 / art_w).min(rect.h as f32 / art_h).min(1.0);
    let (w, h) = ((art_w * fit).round(), (art_h * fit).round());
    let x = rect.x as f32 + ((rect.w as f32 - w) / 2.0).floor();
    let y = rect.y as f32 + ((rect.h as f32 - h) / 2.0).floor();
    push_entry_sized(out, entry, x, y, [w, h], depth);
}

pub fn push_flag_entry_clipped_centered(
    out: &mut Vec<SpriteInstance>,
    mut entry: ChromeAtlasEntry,
    rect: RectPx,
    scale: ShellScale,
    depth: f32,
) {
    let [art_w, art_h] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
    if art_w <= 0.0 || art_h <= 0.0 || rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let (art_w_px, art_h_px) = (art_w.round() as i32, art_h.round() as i32);
    let draw_w = art_w.min(rect.w as f32);
    let draw_h = art_h.min(rect.h as f32);
    let x = if art_w_px < rect.w {
        (rect.x + (rect.w - art_w_px) / 2) as f32
    } else {
        rect.x as f32
    };
    let y = if art_h_px < rect.h {
        (rect.y + (rect.h - art_h_px) / 2) as f32
    } else {
        rect.y as f32
    };
    entry.uv_size[0] *= draw_w / art_w;
    entry.uv_size[1] *= draw_h / art_h;
    push_entry_sized(out, entry, x, y, [draw_w, draw_h], depth);
}

pub fn push_list_scroll_art(
    out: &mut Vec<SpriteInstance>,
    art: &ListScrollArt,
    (bar, thumb, arrow_h): (RectPx, RectPx, i32),
    pressed: Option<ListScrollPart>,
    scale: ShellScale,
    (depth, cap_depth): (f32, f32),
) {
    for ((released, pressed_art, part), (x, y)) in [
        (art.up_released, art.up_pressed, ListScrollPart::Up),
        (art.down_released, art.down_pressed, ListScrollPart::Down),
    ]
    .into_iter()
    .zip(scrollbar_arrow_origins(bar, arrow_h))
    {
        let entry = if pressed == Some(part) {
            pressed_art.or(released)
        } else {
            released
        };
        if let Some(entry) = entry {
            push_entry_grown(out, entry, x, y, scale, depth);
        }
    }
    let x = scrollbar_interior(bar).x;
    if let Some(mid) = art.grip_mid {
        let [tile_w, tile_h] = scale.art_size(mid.pixel_size[0], mid.pixel_size[1]);
        let tile_h = tile_h.round() as i32;
        for (y, h) in grip_tiles(thumb, tile_h) {
            let part = ChromeAtlasEntry {
                uv_size: [mid.uv_size[0], mid.uv_size[1] * h as f32 / tile_h as f32],
                ..mid
            };
            push_entry_sized(out, part, x as f32, y as f32, [tile_w, h as f32], depth);
        }
    }
    if let Some(top) = art.grip_top {
        push_entry_grown(out, top, x, thumb.y, scale, cap_depth);
    }
    if let Some(bottom) = art.grip_bottom {
        let h = scale.art_size(bottom.pixel_size[0], bottom.pixel_size[1])[1].round() as i32;
        push_entry_grown(out, bottom, x, thumb.y + thumb.h - h, scale, cap_depth);
    }
}

pub fn paint_chrome(
    atlas: &MainMenuShellChromeAtlas,
    panel: RightPanelRects,
    lower_strip: Option<RectPx>,
    screen_w: i32,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    let column = [
        atlas.right_panel_top_sdtp,
        atlas.right_panel_tile_sdbtnbkgd,
        None,
        atlas.right_panel_bottom_sdbtm,
    ];
    push_right_panel_column(&mut out, panel, column, [CHROME_DEPTH; 4]);
    if let Some(strip) = lower_strip {
        let lower_strip_entry = if screen_w == 640 {
            atlas.lower_side_640_lwscrns
        } else {
            atlas.lower_side_large_lwscrnl
        };
        if let Some(entry) = lower_strip_entry {
            push_entry(&mut out, entry, strip, CHROME_DEPTH);
        }
    }
    out
}

const LOWER_STRIP_END_W: f32 = 16.0;

pub(crate) fn paint_wide_lower_strip(
    entry: Option<ChromeAtlasEntry>,
    strip: RectPx,
    scale: ShellScale,
    depth: f32,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    let Some(entry) = entry else {
        return out;
    };
    let end = (LOWER_STRIP_END_W * scale.factor()).round() as i32;
    let end_u = LOWER_STRIP_END_W / entry.pixel_size[0].max(1.0);
    let mut push = |x: i32, w: i32, from: f32, part: f32| {
        let mut slice = entry;
        slice.uv_origin[0] += entry.uv_size[0] * from;
        slice.uv_size[0] *= part;
        let rect = RectPx::new(strip.x + x, strip.y, w, strip.h);
        push_entry(&mut out, slice, rect, depth);
    };
    push(0, end, 0.0, end_u);
    push(end, strip.w - 2 * end, end_u, 1.0 - 2.0 * end_u);
    push(strip.w - end, end, 1.0 - end_u, end_u);
    out
}

pub fn push_right_panel_column(
    out: &mut Vec<SpriteInstance>,
    panel: RightPanelRects,
    [top, tile, overlay, bottom]: [Option<ChromeAtlasEntry>; 4],
    [top_depth, tile_depth, overlay_depth, bottom_depth]: [f32; 4],
) {
    if let Some(top) = top {
        push_entry(out, top, panel.top, top_depth);
    }
    if let Some(tile) = tile {
        for row in 0..panel.tile_count {
            push_entry(out, tile, panel.tile_row(row), tile_depth);
        }
    }
    if let Some(overlay) = overlay {
        let [w, h] = overlay.pixel_size.map(|side| side.round() as i32);
        for row in 0..panel.tile_count {
            push_entry(out, overlay, panel.row_cell(row, w, h), overlay_depth);
        }
    }
    if let Some(bottom) = bottom {
        push_entry_top_clipped(out, bottom, panel.bottom, panel.stretch().1, bottom_depth);
    }
}

pub(crate) fn paint_top_panel(
    atlas: &MainMenuShellChromeAtlas,
    panel: RightPanelRects,
    art: &[PanelArt],
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    let entry = |art| match art {
        PanelArt::Sdtp(frame) => atlas.top_panel.sdtp.get(frame).copied().flatten(),
        PanelArt::Warning(frame) => atlas.top_panel.warning.get(frame).copied().flatten(),

        PanelArt::MapButton(_) | PanelArt::Scrt(_) | PanelArt::ScrBackdrop => None,
    };
    push_panel_art(&mut out, panel, art, entry, CHROME_DEPTH - 0.00001);
    out
}

pub(crate) fn push_panel_art(
    out: &mut Vec<SpriteInstance>,
    panel: RightPanelRects,
    art: &[PanelArt],
    entry: impl Fn(PanelArt) -> Option<ChromeAtlasEntry>,
    depth: f32,
) {
    let (scale_x, scale_y) = panel.stretch();
    for (index, &art) in art.iter().enumerate() {
        let Some(entry) = entry(art) else {
            continue;
        };
        let w = (entry.pixel_size[0] * scale_x).round() as i32;
        let h = (entry.pixel_size[1] * scale_y).round().max(1.0) as i32;
        let (x, y) = panel_art_origin(panel, art, w, h);
        push_entry(
            out,
            entry,
            RectPx::new(x, y, w, h),
            depth - index as f32 * 1e-6,
        );
    }
}

pub(crate) fn paint_slide_column(
    atlas: &MainMenuShellChromeAtlas,
    panel: RightPanelRects,
    draws: &[ColumnDraw],
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    push_column_frames(
        &mut out,
        panel,
        &atlas.button_wave_frames,
        draws,
        BUTTON_DEPTH,
    );
    out
}

pub(crate) fn push_column_frames(
    out: &mut Vec<SpriteInstance>,
    panel: RightPanelRects,
    frames: &[Option<ChromeAtlasEntry>],
    draws: &[ColumnDraw],
    depth: f32,
) {
    for (index, draw) in draws.iter().enumerate() {
        let Some(entry) = frames.get(draw.frame).copied().flatten() else {
            continue;
        };
        let [w, h] = entry.pixel_size.map(|side| side.round() as i32);
        let cell = panel.row_cell(draw.row as i32, w, h);
        push_entry(out, entry, cell, depth - index as f32 * 1e-7);
    }
}

pub fn column_button(
    atlas: &MainMenuShellChromeAtlas,
    rect: RectPx,
    frame: usize,
    depth: f32,
) -> Option<SpriteInstance> {
    let entry = (*atlas.button_wave_frames.get(frame)?)?;
    use crate::ui::shell::geom::{SDBTNANM_CELL_H, SDBTNANM_CELL_W_NARROW};
    let sx = rect.w as f32 / SDBTNANM_CELL_W_NARROW as f32;
    let sy = rect.h as f32 / SDBTNANM_CELL_H as f32;
    let [w, h] = [entry.pixel_size[0] * sx, entry.pixel_size[1] * sy];
    let x = rect.x as f32 + (rect.w as f32 - w);
    let y = rect.y as f32 + (rect.h as f32 - h) * 0.5;
    Some(entry_sprite(entry, x, y, [w, h], depth))
}

pub(crate) fn shuttered_column(panel: RightPanelRects) -> Vec<ColumnDraw> {
    (0..panel.tile_count.max(0) as u32)
        .map(|row| ColumnDraw { row, frame: 10 })
        .collect()
}

pub fn paint_warning_monitor(
    atlas: &MainMenuShellChromeAtlas,
    monitor: RectPx,
    frame: usize,
    scale: ShellScale,
) -> Option<SpriteInstance> {
    let entry = *atlas.warning_monitor_frames.get(frame)?;
    paint_scaled_warning_monitor(entry, monitor, scale)
}

fn paint_scaled_warning_monitor(
    entry: MainMenuShellChromeEntry,
    monitor: RectPx,
    scale: ShellScale,
) -> Option<SpriteInstance> {

    if scale.factor() < 1.0 {
        return paint_kind4_static(entry, monitor, scale);
    }
    let native_window = scale.base_rect(monitor);
    let mut sprite =
        paint_kind4_static(entry, native_window, crate::ui::shell::geom::RETAIL_SCALE)?;
    let drawn = scale.scale_rect(RectPx::new(
        sprite.position[0] as i32,
        sprite.position[1] as i32,
        sprite.size[0] as i32,
        sprite.size[1] as i32,
    ));
    sprite.position = [drawn.x as f32, drawn.y as f32];
    sprite.size = [drawn.w as f32, drawn.h as f32];
    Some(sprite)
}

pub fn paint_kind4_static(
    entry: MainMenuShellChromeEntry,
    window: RectPx,
    scale: ShellScale,
) -> Option<SpriteInstance> {
    let shape_w = (entry.pixel_size[0] * scale.factor()).round() as i32;
    let shape_h = (entry.pixel_size[1] * scale.factor()).round() as i32;
    if shape_w <= 0 || shape_h <= 0 {
        return None;
    }
    let x = window.x
        + if window.w > shape_w {
            (window.w - shape_w) / 2
        } else {
            0
        };
    let y = window.y
        + if window.h > shape_h {
            (window.h - shape_h) / 2
        } else {
            0
        };
    let draw_w = shape_w.min(window.w);
    let draw_h = shape_h.min(window.h);
    let part = ChromeAtlasEntry {
        uv_size: [
            entry.uv_size[0] * draw_w as f32 / shape_w as f32,
            entry.uv_size[1] * draw_h as f32 / shape_h as f32,
        ],
        ..entry
    };
    let size = [draw_w as f32, draw_h as f32];
    Some(entry_sprite(
        part,
        x as f32,
        y as f32,
        size,
        STATIC_IMAGE_DEPTH,
    ))
}

pub fn paint_labels_scaled(
    font: &BitFont,
    labels: &[PaintLabel<'_>],
    scale: f32,
) -> Vec<ShellTextDraw> {
    paint_labels_at_depth_scaled(font, labels, TEXT_DEPTH, scale)
}

pub fn paint_labels_at_depth_scaled(
    font: &BitFont,
    labels: &[PaintLabel<'_>],
    depth: f32,
    scale: f32,
) -> Vec<ShellTextDraw> {
    labels
        .iter()
        .map(|label| {
            let text_rect = crate::render::shell_text::TextRect::of(label.rect);
            match label.path_a_reveal {
                Some(reveal) => crate::render::shell_text::draw_in_rect_path_a_scaled(
                    font,
                    label.text.as_ref(),
                    text_rect,
                    label.align,
                    [0.0, 0.0],
                    depth,
                    reveal,
                    scale,
                ),
                None => crate::render::shell_text::draw_in_rect_scaled(
                    font,
                    label.text.as_ref(),
                    text_rect,
                    label.rgb,
                    label.align,
                    [0.0, 0.0],
                    depth,
                    scale,
                ),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
pub struct ModalButtonFrames {
    pub up: Option<SkirmishShellChromeEntry>,
    pub disabled: Option<SkirmishShellChromeEntry>,
    pub pressed: Option<SkirmishShellChromeEntry>,
}

impl ModalButtonFrames {

    pub fn select(self, pressed: bool, enabled: bool) -> Option<SkirmishShellChromeEntry> {
        if !enabled {
            self.disabled
        } else if pressed {
            self.pressed
        } else {
            self.up
        }
    }
}

#[derive(Clone, Copy)]
pub struct ModalDepths {
    pub background: f32,
    pub button: f32,
    pub text: f32,
}

pub struct ModalDraw {
    pub sprites: Vec<SpriteInstance>,
    pub text: Vec<ShellTextDraw>,
}

#[derive(Clone, Copy)]
pub struct ModalButton {
    pub rect: RectPx,
    pub pressed: bool,
    pub enabled: bool,
}

pub fn paint_modal_sprites(
    background: Option<SkirmishShellChromeEntry>,
    button_frames: ModalButtonFrames,
    dialog: RectPx,
    buttons: &[ModalButton],
    scale: ShellScale,
    depths: ModalDepths,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    if let Some(mut bg) = background {

        let grown = scale.art_size(bg.pixel_size[0], bg.pixel_size[1]);
        let size = [
            grown[0].min(dialog.w.max(0) as f32),
            grown[1].min(dialog.h.max(0) as f32),
        ];
        bg.uv_size = [
            bg.uv_size[0] * size[0] / grown[0],
            bg.uv_size[1] * size[1] / grown[1],
        ];
        push_entry_sized(
            &mut out,
            bg,
            dialog.x as f32,
            dialog.y as f32,
            size,
            depths.background,
        );
    }
    for button in buttons {
        if let Some(entry) = button_frames.select(button.pressed, button.enabled) {
            let [x, y] = modal_button_centered_position(button.rect, entry, scale);
            push_entry_sized(
                &mut out,
                entry,
                x,
                y,
                scale.art_size(entry.pixel_size[0], entry.pixel_size[1]),
                depths.button,
            );
        }
    }
    out
}

fn modal_button_centered_position(
    rect: RectPx,
    entry: SkirmishShellChromeEntry,
    scale: ShellScale,
) -> [f32; 2] {
    let [art_w, art_h] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
    let (art_w, art_h) = (art_w.round() as i32, art_h.round() as i32);
    [
        (rect.x + (rect.w - art_w) / 2) as f32,
        (rect.y + (rect.h - art_h) / 2) as f32,
    ]
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::ui::shell::geom::RIGHT_PANEL_WIDTH;

    fn fake_entry(w: f32, h: f32) -> MainMenuShellChromeEntry {
        MainMenuShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [w, h],
        }
    }

    fn one_sprite(push: impl Fn(&mut Vec<SpriteInstance>)) -> SpriteInstance {
        let mut out = Vec::new();
        push(&mut out);
        out.pop().expect("one instance")
    }

    #[test]
    fn panel_stretch_reads_the_layout_not_the_screen() {

        let retail = crate::ui::shell::geom::right_panel_rects(1024, 768);
        assert_eq!(retail.stretch(), (1.0, 1.0));

        let double = retail.scaled(crate::ui::shell::geom::shell_scale(1600, 1200));
        assert_eq!(double.stretch(), (2.0, 2.0));

        for (w, h) in [(800, 1200), (1600, 600)] {
            let panel = retail.scaled(crate::ui::shell::geom::shell_scale(w, h));
            assert_eq!(panel.stretch(), (1.0, 1.0), "{w}x{h}");
            assert_eq!(panel.tile.w, RIGHT_PANEL_WIDTH, "{w}x{h}");
        }
    }

    #[test]
    fn clipped_top_stretches_the_destination_and_keeps_the_source_rows() {
        let entry = fake_entry(168.0, 65.0);
        let retail = one_sprite(|out| {
            push_entry_top_clipped(
                out,
                entry,
                RectPx::new(632, 577, 168, 23),
                1.0,
                CHROME_DEPTH,
            )
        });
        assert_eq!(retail.size, [168.0, 23.0]);
        assert_eq!(retail.uv_size[1], 23.0 / 65.0);

        let stretched = one_sprite(|out| {
            push_entry_top_clipped(
                out,
                entry,
                RectPx::new(1264, 1154, 336, 46),
                2.0,
                CHROME_DEPTH,
            )
        });
        assert_eq!(stretched.size, [336.0, 46.0]);
        assert_eq!(stretched.uv_size, retail.uv_size);
        assert_eq!(stretched.uv_origin, retail.uv_origin);
    }

    #[test]
    fn warning_monitor_centers_before_integer_upscaling() {

        let window = RectPx::new(670, 47, 93, 55);
        let entry = fake_entry(92.0, 53.0);
        let retail =
            paint_scaled_warning_monitor(entry, window, crate::ui::shell::geom::RETAIL_SCALE)
                .unwrap();
        assert_eq!(retail.position, [670.0, 48.0]);
        let scale = crate::ui::shell::geom::shell_scale(1600, 1200);
        let scaled = paint_scaled_warning_monitor(entry, scale.scale_rect(window), scale).unwrap();
        assert_eq!(scaled.position, [1340.0, 96.0]);
        assert_eq!(scaled.size, [184.0, 106.0]);
    }

    #[test]
    fn warning_monitor_preserves_retail_640_and_downscaled_placement() {
        let entry = fake_entry(92.0, 53.0);
        let retail = paint_scaled_warning_monitor(
            entry,
            RectPx::new(510, 47, 93, 55),
            crate::ui::shell::geom::RETAIL_SCALE,
        )
        .unwrap();
        assert_eq!(retail.position, [510.0, 48.0]);
        let scale = crate::ui::shell::geom::shell_scale(400, 300);
        let window = scale.scale_rect(RectPx::new(670, 47, 93, 55));
        let old = paint_kind4_static(entry, window, scale).unwrap();
        let new = paint_scaled_warning_monitor(entry, window, scale).unwrap();
        assert_eq!(new.position, old.position);
        assert_eq!(new.size, old.size);
    }

    #[test]
    fn warning_monitor_edges_follow_fractional_letterboxed_panel_scaling() {
        let scale = crate::ui::shell::geom::shell_scale(1920, 1080);
        let window = scale.scale_rect(RectPx::new(670, 47, 93, 55));
        let sprite = paint_scaled_warning_monitor(fake_entry(92.0, 53.0), window, scale).unwrap();
        assert_eq!(sprite.position, [1446.0, 86.0]);

        assert_eq!(sprite.size, [166.0, 96.0]);
    }

    #[test]
    fn warning_monitor_shape_follows_the_layout_scale() {
        let entry = fake_entry(62.0, 44.0);
        let window = RectPx::new(640, 30, 200, 200);
        let retail =
            paint_kind4_static(entry, window, crate::ui::shell::geom::RETAIL_SCALE).expect("shape");
        assert_eq!(retail.size, [62.0, 44.0]);

        assert_eq!(retail.position, [709.0, 108.0]);

        let stretched = paint_kind4_static(
            entry,
            window,
            crate::ui::shell::geom::shell_scale(1600, 1200),
        )
        .expect("shape");

        assert_eq!(stretched.size, [124.0, 88.0]);
        assert_eq!(stretched.position, [678.0, 86.0]);
    }

    #[test]
    fn campaign_score_emblem_uses_kind4_centering_and_clips_to_static_client() {
        let layout = crate::ui::campaign_score_shell::CampaignScoreLayout::compute(
            Default::default(),
            800,
            600,
            0,
        );
        let window = layout
            .control_rect(crate::ui::campaign_score_shell::SCORE_ART_REGION_STATIC)
            .expect("campaign score art static");

        assert_eq!(window, RectPx::new(104, 142, 424, 220));
        let sprite = paint_kind4_static(
            fake_entry(424.0, 220.0),
            window,
            crate::ui::shell::geom::RETAIL_SCALE,
        )
        .expect("kind-4 SCRA frame");

        assert_eq!(sprite.position, [104.0, 142.0]);
        assert_eq!(sprite.size, [424.0, 220.0]);
        assert_eq!(sprite.uv_size, [1.0, 1.0]);
    }

    fn fake_skirmish_entry(
        uv_origin: [f32; 2],
        uv_size: [f32; 2],
        pixel_size: [f32; 2],
    ) -> SkirmishShellChromeEntry {
        SkirmishShellChromeEntry {
            uv_origin,
            uv_size,
            pixel_size,
        }
    }

    const MODAL_DEPTHS: ModalDepths = ModalDepths {
        background: 0.5,
        button: 0.4,
        text: 0.3,
    };

    #[test]
    fn modal_labels_grow_with_the_panel_and_button_art() {
        let font = crate::render::bit_font::tests::make_test_font(&[(b'A' as u16, 6)], 4);
        let draw = |scale: ShellScale| {
            let rect = scale.scale_rect(RectPx::new(175, 137, 451, 326));
            let sprites = paint_modal_sprites(
                Some(fake_skirmish_entry([0.0; 2], [1.0; 2], [451.0, 326.0])),
                ModalButtonFrames::default(),
                rect,
                &[],
                scale,
                MODAL_DEPTHS,
            );
            let label = PaintLabel {
                text: "A".into(),
                rect,
                align: ShellAlign::NONE,
                rgb: SHELL_TEXT_RGB_ENABLED,
                path_a_reveal: None,
            };
            let text =
                paint_labels_at_depth_scaled(&font, &[label], MODAL_DEPTHS.text, scale.factor());
            ModalDraw { sprites, text }
        };
        let retail = draw(crate::ui::shell::geom::RETAIL_SCALE);
        let fitted = draw(crate::ui::shell::geom::shell_scale(1600, 1200));
        assert_eq!(fitted.sprites[0].size, [902.0, 652.0]);
        let glyph = &retail.text[0].instances[0];
        let grown = &fitted.text[0].instances[0];
        assert_eq!(grown.size, glyph.size.map(|v| v * 2.0));
        assert_eq!(grown.position, glyph.position.map(|v| v * 2.0));
        assert_eq!(fitted.text[0].scissor.w, retail.text[0].scissor.w * 2);
    }

    #[test]
    fn modal_sprites_use_pressed_frame_centered_on_control() {
        let bg = fake_skirmish_entry([0.1, 0.1], [0.2, 0.2], [200.0, 120.0]);
        let up = fake_skirmish_entry([0.3, 0.0], [0.05, 0.05], [80.0, 20.0]);
        let pressed_frame = fake_skirmish_entry([0.6, 0.0], [0.05, 0.05], [80.0, 20.0]);
        let frames = ModalButtonFrames {
            up: Some(up),
            disabled: None,
            pressed: Some(pressed_frame),
        };
        let dialog = RectPx::new(300, 200, 200, 120);
        let ok = RectPx::new(360, 290, 90, 30);

        let sprites = paint_modal_sprites(
            Some(bg),
            frames,
            dialog,
            &[ModalButton {
                rect: ok,
                pressed: true,
                enabled: true,
            }],
            crate::ui::shell::geom::RETAIL_SCALE,
            MODAL_DEPTHS,
        );
        assert_eq!(sprites.len(), 2);

        assert_eq!(sprites[0].position, [300.0, 200.0]);
        assert_eq!(sprites[0].size, [200.0, 120.0]);
        assert_eq!(sprites[0].uv_origin, bg.uv_origin);
        assert_eq!(sprites[0].depth, MODAL_DEPTHS.background);

        assert_eq!(sprites[1].uv_origin, pressed_frame.uv_origin);
        assert_eq!(
            sprites[1].position,
            [(360 + (90 - 80) / 2) as f32, (290 + (30 - 20) / 2) as f32]
        );
        assert_eq!(sprites[1].size, [80.0, 20.0]);
        assert_eq!(sprites[1].depth, MODAL_DEPTHS.button);
    }

    #[test]
    fn modal_sprites_grow_with_a_stretched_page() {
        let bg = fake_skirmish_entry([0.1, 0.1], [0.2, 0.2], [200.0, 120.0]);
        let up = fake_skirmish_entry([0.3, 0.0], [0.05, 0.05], [80.0, 20.0]);
        let frames = ModalButtonFrames {
            up: Some(up),
            disabled: None,
            pressed: None,
        };
        let sprites = paint_modal_sprites(
            Some(bg),
            frames,
            RectPx::new(600, 400, 400, 240),
            &[ModalButton {
                rect: RectPx::new(720, 580, 180, 60),
                pressed: false,
                enabled: true,
            }],
            crate::ui::shell::geom::shell_scale(1600, 1200),
            MODAL_DEPTHS,
        );
        assert_eq!(sprites[0].size, [400.0, 240.0]);
        assert_eq!(sprites[1].size, [160.0, 40.0]);
        assert_eq!(sprites[1].position, [730.0, 590.0]);
    }

    #[test]
    fn modal_sprites_draw_multiple_buttons() {
        let up = fake_skirmish_entry([0.3, 0.0], [0.05, 0.05], [80.0, 20.0]);
        let pressed_frame = fake_skirmish_entry([0.6, 0.0], [0.05, 0.05], [80.0, 20.0]);
        let frames = ModalButtonFrames {
            up: Some(up),
            disabled: None,
            pressed: Some(pressed_frame),
        };

        let sprites = paint_modal_sprites(
            None,
            frames,
            RectPx::new(0, 0, 10, 10),
            &[
                ModalButton {
                    rect: RectPx::new(100, 100, 90, 30),
                    pressed: true,
                    enabled: true,
                },
                ModalButton {
                    rect: RectPx::new(100, 140, 90, 30),
                    pressed: false,
                    enabled: true,
                },
            ],
            crate::ui::shell::geom::RETAIL_SCALE,
            MODAL_DEPTHS,
        );
        assert_eq!(sprites.len(), 2);
        assert_eq!(sprites[0].uv_origin, pressed_frame.uv_origin);
        assert_eq!(sprites[1].uv_origin, up.uv_origin);
    }
}
