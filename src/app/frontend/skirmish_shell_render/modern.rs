use jimao_gui::{Gui, NodeId, NodeKind, Prop, Value};

use crate::app::AppState;
use crate::app::frontend::headquarters_art::{HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::{preview_zoom, shell_layout, shell_pass};
use crate::i18n::tr;
use crate::render::batch::SpriteInstance;
use crate::ui::shell::geom::{ShellAlign, ShellScale};
use crate::ui::skirmish_shell::{
    ChooseMapModalLayout, RectPx, SavedSeedBrowserState, SavedSeedLayout, SkirmishShellAction,
    choose_map_page, command, game_options, random_map_page, saved_seed_browser as seeds,
};

use super::{headquarters_controls as controls, preview, shell_box, text};

const INK: [f32; 3] = [0.036, 0.065, 0.059];
const GROUND: [f32; 3] = [0.071, 0.112, 0.102];
const LINE: [f32; 3] = [0.24, 0.38, 0.34];
const ACCENT: [f32; 3] = [0.45, 0.83, 0.70];
const MUTED: [f32; 3] = [0.60, 0.69, 0.65];
const TEXT: [f32; 3] = controls::TEXT_RGB;
const PANEL: [f32; 3] = [0.054, 0.098, 0.089];
const ACTIVE_FIELD: [f32; 3] = [0.11, 0.20, 0.17];

#[derive(Default)]
struct Paint {
    shapes: Vec<SpriteInstance>,
    text: Vec<SpriteInstance>,
}

impl Paint {
    fn fill(&mut self, bounds: RectPx, depth: f32, color: [f32; 3], alpha: f32) {
        if bounds.w > 0 && bounds.h > 0 {
            self.shapes.push(quad(bounds, depth, color, alpha));
        }
    }

    fn framed(&mut self, bounds: RectPx, depth: f32, color: [f32; 3], active: bool) {
        self.fill(bounds, depth, if active { ACCENT } else { LINE }, 1.0);
        self.fill(inset(bounds, 1, 1), depth - 0.002, color, 1.0);
    }

    fn line(&mut self, art: &HeadquartersArt, value: &str, bounds: RectPx, style: TextStyle) {
        if !value.is_empty() && bounds.w > 0 && bounds.h > 0 {
            self.text.extend(art.font.line(value, bounds, style));
        }
    }

    fn card(&mut self, bounds: RectPx, depth: f32) {
        self.fill(bounds, depth, LINE, 0.92);
        self.fill(inset(bounds, 1, 1), depth - 0.002, PANEL, 0.96);
    }

    fn checkbox(
        &mut self,
        art: &HeadquartersArt,
        rect: RectPx,
        title: &str,
        scale: f32,
        depth: f32,
        checked: bool,
        hot: bool,
        enabled: bool,
    ) {
        let px = |n: i32| (n as f32 * scale).round() as i32;
        if hot || checked {
            self.fill(rect, depth, if hot { ACTIVE_FIELD } else { GROUND }, 0.85);
        }
        let edge = (rect.h - 2).min(px(15)).max(1);
        let mark = RectPx::new(rect.x + px(5), rect.y + (rect.h - edge) / 2, edge, edge);
        self.framed(mark, depth - 0.005, INK, hot || checked);
        if checked {
            self.fill(
                inset(mark, px(3).max(2), px(3).max(2)),
                depth - 0.01,
                ACCENT,
                1.0,
            );
        }
        let offset = edge + px(13);
        let label = RectPx::new(rect.x + offset, rect.y, (rect.w - offset).max(0), rect.h);
        self.line(
            art,
            title,
            label,
            style(
                13.5 * scale,
                false,
                TextAlign::Left,
                if enabled { TEXT } else { MUTED },
                depth - 0.03,
            ),
        );
    }
}

fn heading(
    paint: &mut Paint,
    art: &HeadquartersArt,
    scale: ShellScale,
    text: &str,
    rect: RectPx,
    pixels: f32,
    depth: f32,
) {
    paint.line(
        art,
        text,
        scale.scale_rect(rect),
        style(pixels * scale.factor(), true, TextAlign::Left, TEXT, depth),
    );
}

fn style(pixels: f32, bold: bool, align: TextAlign, color: [f32; 3], depth: f32) -> TextStyle {
    TextStyle {
        pixels,
        bold,
        align,
        color,
        depth,
    }
}

fn inset(rect: RectPx, x: i32, y: i32) -> RectPx {
    RectPx::new(
        rect.x + x,
        rect.y + y,
        (rect.w - x * 2).max(0),
        (rect.h - y * 2).max(0),
    )
}

fn prop(gui: &Gui, node: NodeId, prop: Prop) -> Option<&Value> {
    gui.get(node, prop).ok().flatten()
}

fn int(gui: &Gui, node: NodeId, key: Prop, default: i32) -> i32 {
    match prop(gui, node, key) {
        Some(Value::Int(value)) => *value,
        _ => default,
    }
}

fn flag(gui: &Gui, node: NodeId, key: Prop, default: bool) -> bool {
    match prop(gui, node, key) {
        Some(Value::Bool(value)) => *value,
        _ => default,
    }
}

fn string(gui: &Gui, node: NodeId) -> &str {
    [Prop::Text, Prop::Label]
        .into_iter()
        .find_map(|key| match prop(gui, node, key) {
            Some(Value::Text(value)) => Some(value.as_str()),
            _ => None,
        })
        .unwrap_or_default()
}

fn items(gui: &Gui, node: NodeId, key: Prop) -> &[String] {
    match prop(gui, node, key) {
        Some(Value::Items(items)) => items,
        _ => &[],
    }
}

fn alignment(gui: &Gui, node: NodeId) -> TextAlign {
    let flags = int(gui, node, Prop::Align, 0);
    if flags & i32::from(ShellAlign::H_CENTER.0) != 0 {
        TextAlign::Center
    } else if flags & i32::from(ShellAlign::H_RIGHT.0) != 0 {
        TextAlign::Right
    } else {
        TextAlign::Left
    }
}

type Rows = Vec<(String, bool)>;

struct PageUi<'a> {
    gui: &'a Gui,
    root: NodeId,
    scale: ShellScale,
    primary: fn(i32) -> bool,
    rows: &'a dyn Fn(i32) -> Option<Rows>,
    caption: &'a dyn Fn(i32) -> Option<String>,
}

impl PageUi<'_> {
    fn paint(&self, paint: &mut Paint, art: &HeadquartersArt, state: &AppState, depth: f32) {
        let gui = self.gui;
        let scale = self.scale.factor();
        let px = |value: f32| value * scale;
        let padding = px(4.0).round().max(2.0) as i32;
        let font_px = px(13.5);
        let label_depth = depth - 0.03;
        let active_popup = gui.popup();
        let mut popup_in_page = None;
        gui.tree().walk_visible(self.root, |node| {
            let (Ok(kind), Ok(rect)) = (gui.tree().kind(node), gui.tree().screen_rect(node)) else {
                return;
            };
            if rect.w <= 0 || rect.h <= 0 {
                return;
            }
            if active_popup == Some(node) {
                popup_in_page = Some(node);
            }
            let id = gui.id_of(node).unwrap_or_default();
            let label = (self.caption)(id);
            let title = label.as_deref().unwrap_or_else(|| string(gui, node));
            let enabled = flag(gui, node, Prop::Enabled, true);
            let hot = gui.hovered() == Some(node) || gui.focused_control() == Some(node);
            let color = if enabled { TEXT } else { MUTED };
            let center = TextAlign::Center;
            let left = TextAlign::Left;
            let render = |paint: &mut Paint, title: &str, at, size, bold, align, tint| {
                paint.line(art, title, at, style(size, bold, align, tint, label_depth));
            };
            match kind {
                NodeKind::Button if id == 5000 => paint.checkbox(
                    art,
                    rect,
                    title,
                    scale,
                    depth,
                    flag(gui, node, Prop::Toggled, false),
                    hot,
                    enabled,
                ),
                NodeKind::Button => render(
                    paint,
                    title,
                    inset(rect, padding, 0),
                    px(15.0),
                    true,
                    center,
                    if enabled {
                        controls::button_text((self.primary)(id))
                    } else {
                        MUTED
                    },
                ),
                NodeKind::Text => {
                    if id == 0 || title.contains('\n') {
                        paint.text.extend(art.font.paragraph(
                            title,
                            rect,
                            style(font_px, false, alignment(gui, node), color, label_depth),
                        ));
                    } else {
                        render(
                            paint,
                            title,
                            rect,
                            font_px,
                            false,
                            alignment(gui, node),
                            color,
                        );
                    }
                }
                NodeKind::Checkbox => paint.checkbox(
                    art,
                    rect,
                    title,
                    scale,
                    depth,
                    flag(gui, node, Prop::Checked, false),
                    hot,
                    enabled,
                ),
                NodeKind::Edit => {
                    let edit = gui.edit_state(node);
                    let focused = edit.as_ref().is_some_and(|edit| edit.focused);
                    let search = id == i32::from(choose_map_page::MAP_SEARCH);
                    let field = inset(rect, padding, 0);
                    paint.framed(rect, depth, INK, hot);
                    let mut value = if let Some(label) = &label {
                        label.clone()
                    } else if focused {
                        edit.as_ref()
                            .map_or_else(|| title.to_owned(), |edit| edit.painted_text())
                    } else {
                        title.to_owned()
                    };
                    let is_hint = value.is_empty() && search;
                    if is_hint {
                        value = tr("JIM:MapSearchHint");
                    }
                    if flag(gui, node, Prop::AllSelected, false) && focused && !value.is_empty() {
                        let selection = RectPx::new(
                            field.x,
                            rect.y + 2,
                            (art.font.width(&value, font_px, false).ceil() as i32).min(field.w),
                            rect.h - 4,
                        );
                        paint.fill(selection, depth - 0.01, LINE, 1.0);
                    }
                    if search && !is_hint {
                        while !value.is_empty()
                            && art.font.width(&value, font_px, false) > field.w as f32 - 2.0
                        {
                            value.drain(..value.chars().next().expect("nonempty").len_utf8());
                        }
                    }
                    render(
                        paint,
                        &value,
                        field,
                        font_px,
                        false,
                        left,
                        if is_hint { MUTED } else { color },
                    );
                    if focused {
                        let caret = if search {
                            if is_hint {
                                0.0
                            } else {
                                art.font.width(&value, font_px, false)
                            }
                        } else {
                            edit.as_ref().map_or(0.0, |edit| {
                                let start = edit.first_visible_unit.min(edit.units.len());
                                let end = edit.caret.max(start).min(edit.units.len());
                                let prefix = String::from_utf16_lossy(&edit.units[start..end]);
                                art.font.width(&prefix, font_px, false)
                            })
                        };
                        let x = field.x + caret.round() as i32;
                        if x < field.x + field.w {
                            paint.fill(
                                RectPx::new(x, rect.y + 3, 1, rect.h - 6),
                                label_depth - 0.002,
                                ACCENT,
                                1.0,
                            );
                        }
                    }
                }
                NodeKind::Trackbar => {
                    let Some(range) = gui.trackbar_range(node) else {
                        return;
                    };
                    let show_value = flag(gui, node, Prop::ShowValue, true);
                    let value = int(gui, node, Prop::Pos, range.min);
                    let mid = rect.y + rect.h / 2;
                    let value_width = if show_value {
                        px(range.reserve as f32).round() as i32
                    } else {
                        0
                    };
                    let track =
                        RectPx::new(rect.x + 1, mid - 1, (rect.w - value_width - 2).max(1), 2);
                    paint.fill(track, depth, LINE, 1.0);
                    let handle = rect.x + range.thumb_left_in(value, rect, self.scale);
                    paint.fill(
                        RectPx::new(track.x, track.y, (handle - track.x).max(0), track.h),
                        depth - 0.004,
                        ACCENT,
                        1.0,
                    );
                    paint.fill(
                        RectPx::new(handle, mid - 6, px(5.0).round().max(3.0) as i32, 12),
                        depth - 0.01,
                        ACCENT,
                        1.0,
                    );
                    if show_value {
                        let plaque =
                            RectPx::new(rect.x + rect.w - value_width, rect.y, value_width, rect.h);
                        let shown = if title.is_empty() {
                            range.stepped(value).to_string()
                        } else {
                            title.into()
                        };
                        render(paint, &shown, plaque, px(12.5), true, center, color);
                    }
                }
                NodeKind::Combo => {
                    let at = jimao_gui::shell::combobox::combo_face_rect(rect, self.scale);
                    paint.framed(at, depth, INK, hot);
                    let arrow_width = px(12.0).round().min((at.w / 2) as f32) as i32;
                    let stroke = RectPx::new(at.x + at.w - arrow_width, at.y, arrow_width, at.h);
                    let center_x = stroke.x + stroke.w / 2;
                    let center_y = stroke.y + stroke.h / 2;
                    let unit = px(1.0).round().max(1.0) as i32;
                    for step in 0..3 {
                        let width = (5 - 2 * step) * unit;
                        let arrow = RectPx::new(
                            center_x - width / 2,
                            center_y - unit + step * unit,
                            width,
                            unit,
                        );
                        paint.fill(arrow, label_depth, ACCENT, 1.0);
                    }
                    let mut face = inset(at, padding, 0);
                    face.w = (face.w - arrow_width).max(0);
                    let selected = usize::try_from(int(gui, node, Prop::Selected, -1)).ok();
                    if let Some(swatch) = selected.and_then(|row| swatch(state, gui, node, row)) {
                        paint.fill(inset(face, 1, 4), depth - 0.01, swatch, 1.0);
                    } else {
                        let selected =
                            selected.and_then(|row| items(gui, node, Prop::Items).get(row));
                        let shown = if title.is_empty() {
                            selected.map_or("", String::as_str)
                        } else {
                            title
                        };
                        render(paint, shown, face, font_px, false, left, color);
                    }
                }
                NodeKind::List => {
                    let (Some(view), Some(geometry)) =
                        (gui.list_view(node), gui.list_geometry(node))
                    else {
                        return;
                    };
                    paint.framed(rect, depth, INK, false);
                    let supplied = (self.rows)(id);
                    let names = items(gui, node, Prop::Items);
                    for visible in 0..geometry
                        .visible_rows
                        .min(view.rows.saturating_sub(view.top))
                    {
                        let index = visible + view.top;
                        let row = geometry.row(visible);
                        if Some(index) == view.selected {
                            paint.fill(row, depth - 0.008, ACTIVE_FIELD, 1.0);
                            paint.fill(
                                RectPx::new(row.x, row.y, 2, row.h),
                                depth - 0.012,
                                ACCENT,
                                1.0,
                            );
                        } else if visible % 2 == 1 {
                            paint.fill(row, depth - 0.007, GROUND, 0.60);
                        }
                        let title = supplied
                            .as_ref()
                            .and_then(|rows| rows.get(index).map(|row| row.0.as_str()))
                            .or_else(|| names.get(index).map(String::as_str));
                        if let Some(title) = title {
                            render(
                                paint,
                                title,
                                inset(row, padding, 0),
                                font_px,
                                false,
                                left,
                                color,
                            );
                        }
                    }
                    if view.rows == 0 && !title.is_empty() {
                        render(
                            paint,
                            title,
                            inset(rect, padding, padding),
                            font_px,
                            false,
                            center,
                            MUTED,
                        );
                    }
                    if let Some(thumb) = geometry.thumb {
                        paint.fill(thumb, depth - 0.008, LINE, 1.0);
                    }
                }
                NodeKind::ScrollBar => {
                    if let Some(view) = gui.scrollbar_view(node) {
                        paint.framed(view.bar, depth, INK, hot || view.held);
                        paint.fill(inset(view.thumb, 2, 1), depth - 0.01, ACCENT, 0.74);
                        let h = px(6.0).round() as i32;
                        for y in [view.bar.y + 3, view.bar.y + view.bar.h - h - 3] {
                            paint.fill(
                                RectPx::new(view.bar.x + (view.bar.w - h) / 2, y, h, 2),
                                depth - 0.011,
                                LINE,
                                1.0,
                            );
                        }
                    }
                }
                NodeKind::Bar => {
                    let value = int(gui, node, Prop::Pos, 0).clamp(0, 100);
                    paint.fill(rect, depth, INK, 1.0);
                    paint.fill(
                        RectPx::new(rect.x, rect.y, rect.w * value / 100, rect.h),
                        depth - 0.01,
                        ACCENT,
                        1.0,
                    );
                }
                _ => {}
            }
        });

        let Some(node) = popup_in_page else {
            return;
        };
        let Some(dropdown) = gui.combo_drop_down(node) else {
            return;
        };
        let popup = dropdown.popup;
        let depth = depth - 0.07;
        paint.framed(popup.rect, depth, INK, true);
        let supplied = gui.id_of(node).and_then(self.rows);
        let names = items(gui, node, Prop::Items);
        for index in popup.first..popup.first + popup.visible_rows {
            let Some(row) = popup.row_rect(index) else {
                continue;
            };
            if dropdown.hot_row == Some(index) {
                paint.fill(row, depth - 0.008, GROUND, 1.0);
            }
            let at = inset(row, padding, 0);
            if let Some(swatch) = swatch(state, gui, node, index) {
                paint.fill(inset(at, 1, 4), depth - 0.01, swatch, 1.0);
                continue;
            }
            let (title, allowed) = supplied
                .as_ref()
                .and_then(|rows| rows.get(index))
                .map(|(text, enabled)| (text.as_str(), *enabled))
                .unwrap_or_else(|| (names.get(index).map_or("", String::as_str), true));
            paint.line(
                art,
                title,
                at,
                style(
                    font_px,
                    false,
                    TextAlign::Left,
                    if allowed { TEXT } else { MUTED },
                    depth - 0.025,
                ),
            );
        }
        if let Some(thumb) = popup.thumb() {
            paint.fill(thumb, depth - 0.01, LINE, 1.0);
        }
    }
}

fn swatch(state: &AppState, gui: &Gui, node: NodeId, row: usize) -> Option<[f32; 3]> {
    let index = items(gui, node, Prop::Swatches).get(row)?.parse().ok()?;
    Some(super::controls::house_color_tint(
        crate::app::state::active_rules(&state.frontend, &state.match_state),
        index,
    ))
}

fn browser_page<'a, I>(
    browser: &'a SavedSeedBrowserState<I>,
    layout: &SavedSeedLayout,
    rows: &'a dyn Fn(i32) -> Option<Rows>,
    caption: &'a dyn Fn(i32) -> Option<String>,
) -> Option<PageUi<'a>> {
    Some(PageUi {
        gui: browser.ui.gui(),
        root: browser.ui.root_in(seeds::BROWSER_DIALOG)?,
        scale: layout.scale,
        primary: |id| id == i32::from(seeds::ACTION),
        rows,
        caption,
    })
}
fn add_browser<'a, I>(
    browser: &'a SavedSeedBrowserState<I>,
    layout: &SavedSeedLayout,
    random_maps: bool,
    art: &'a HeadquartersArt,
    state: &AppState,
    paint: &mut Paint,
    skins: &mut Vec<shell_pass::TexturedDraw<'a>>,
) {
    let rows = |id| {
        (id == i32::from(seeds::LIST)).then(|| {
            browser
                .entries
                .iter()
                .map(|entry| (entry.description.display_text(), true))
                .collect()
        })
    };
    let caption = |id| {
        let (key, fallback) = match u16::try_from(id).ok()? {
            seeds::TITLE | seeds::ACTION if random_maps => browser.mode.title_label(),
            seeds::PROMPT if random_maps => browser.mode.map_prompt_label(),
            seeds::BACK if random_maps => ("JIM:HqBack", "Back"),
            seeds::TITLE => browser.game_title_label(),
            seeds::PROMPT => browser.mode.prompt_label(),
            _ => return None,
        };
        Some(state.process_assets.csf_label(key, fallback))
    };
    if let Some(page) = browser_page(browser, layout, &rows, &caption) {
        add_page(&page, art, state, paint, skins, 0.50);
    }
    if let Some(prompt) = &browser.prompt {
        add_message(
            &prompt.shell_box(),
            &browser.ui,
            layout.scale.window(),
            art,
            state,
            paint,
            skins,
        );
    }
}

fn add_page<'a>(
    page: &PageUi<'_>,
    art: &'a HeadquartersArt,
    state: &AppState,
    paint: &mut Paint,
    skins: &mut Vec<shell_pass::TexturedDraw<'a>>,
    depth: f32,
) {
    page.paint(paint, art, state, depth);
    skins.push(controls::paint_buttons(
        art,
        page.gui,
        page.root,
        |id| (id != 5000).then(|| controls::button_tone((page.primary)(id))),
        depth - 0.012,
    ));
}

fn add_message<'a>(
    message: &crate::ui::shell::modal::ShellBox,
    controller: &crate::ui::shell::controller::DialogController,
    viewport: RectPx,
    art: &'a HeadquartersArt,
    state: &AppState,
    paint: &mut Paint,
    skins: &mut Vec<shell_pass::TexturedDraw<'a>>,
) {
    let parts = shell_box::skirmish_parts(message, (viewport.w, viewport.h));
    paint.fill(viewport, 0.31, INK, 0.73);
    paint.framed(parts.dialog, 0.30, GROUND, true);
    if let Some(root) = controller.root_in(message.dialog) {
        let option = |id| {
            message
                .buttons
                .iter()
                .find(|button| i32::from(button.id) == id)
                .map(|button| button.caption.clone())
        };
        let page = PageUi {
            gui: controller.gui(),
            root,
            scale: parts.scale,
            primary: |id| id == i32::from(crate::ui::shell::modal::control::OK),
            rows: &|_| None,
            caption: &option,
        };
        add_page(&page, art, state, paint, skins, 0.28);
    } else {
        paint.text.extend(art.font.paragraph(
            &message.body,
            parts.body,
            style(
                15.0 * parts.scale.factor(),
                false,
                TextAlign::Center,
                TEXT,
                0.26,
            ),
        ));
    }
}

fn sync_chooser(state: &mut AppState, layout: &ChooseMapModalLayout) -> Option<NodeId> {
    let frontend = &mut state.frontend;
    let modal = frontend.skirmish_shell_state.choose_map_modal.as_ref()?;
    let controller = &mut frontend.shell_controller;
    let root = choose_map_page::sync_page(controller, modal, layout)?;
    choose_map_page::show_texts(
        controller,
        modal,
        frontend.scenario_catalog.records(),
        false,
        &|key, fallback| text::skirmish_ui_label(&state.process_assets, key, fallback),
    );
    Some(root)
}

fn scene_frame(
    paint: &mut Paint,
    art: &HeadquartersArt,
    state: &AppState,
    layout: &crate::ui::skirmish_shell::SkirmishShellLayout,
    chooser: Option<&ChooseMapModalLayout>,
    random: Option<&crate::ui::skirmish_shell::RandomMapSetupLayout>,
    browsing: bool,
) {
    let scale = layout.scale;
    let heading = |paint: &mut Paint, key: &str, rect: RectPx, pixels| {
        heading(paint, art, scale, &tr(key), rect, pixels, 0.60);
    };
    let screen = layout.screen;
    paint.fill(
        RectPx::new(
            screen.x,
            screen.y,
            screen.w,
            scale.scale_rect(command::HEADER).y,
        ),
        0.88,
        INK,
        0.91,
    );
    let footer_y = scale.scale_rect(RectPx::new(0, 630, 0, 0)).y;
    paint.fill(
        RectPx::new(
            screen.x,
            footer_y,
            screen.w,
            (screen.y + screen.h - footer_y).max(0),
        ),
        0.88,
        INK,
        0.94,
    );
    paint.fill(scale.scale_rect(command::HEADER), 0.87, ACCENT, 0.70);
    paint.line(
        art,
        "JIMAO",
        scale.scale_rect(command::BRAND),
        style(20.0 * scale.factor(), true, TextAlign::Right, ACCENT, 0.60),
    );

    let card = |paint: &mut Paint, rect| paint.card(scale.scale_rect(rect), 0.83);
    if browsing {
        card(paint, command::PRESETS_CARD);
    } else if let Some(random) = random {
        heading(paint, "JIM:HqSkirmishGenerator", command::PAGE_TITLE, 29.0);
        card(paint, command::GENERATOR_CARD);
        card(paint, command::GENERATED_MAP_CARD);
        heading(
            paint,
            "JIM:HqSkirmishGeneration",
            RectPx::new(55, 109, 532, 31),
            20.0,
        );
        heading(
            paint,
            "JIM:HqSkirmishMapPreview",
            RectPx::new(653, 108, 412, 31),
            20.0,
        );
        empty_preview(
            paint,
            art,
            state,
            random.preview,
            "JIM:HqSkirmishGeneratePrompt",
            scale,
        );
    } else if let Some(at) = chooser {
        heading(paint, "JIM:HqSkirmishEngagement", command::PAGE_TITLE, 29.0);
        card(paint, command::MODE_CARD);
        card(paint, command::MAP_LIST_CARD);
        card(paint, command::MAP_DETAIL_CARD);
        heading(
            paint,
            "JIM:HqSkirmishMapPreview",
            RectPx::new(720, 109, 345, 31),
            20.0,
        );
        let shell = &state.frontend.skirmish_shell_state;
        if let Some(modal) = &shell.choose_map_modal
            && let Some(index) = modal.highlighted_filtered_index
            && let Some(name) = text::choose_map_row_name(&state.frontend, modal, index)
        {
            paint.line(
                art,
                &name,
                scale.scale_rect(RectPx::new(720, 461, 345, 46)),
                style(20.0 * scale.factor(), true, TextAlign::Left, TEXT, 0.60),
            );
        }
        empty_preview(
            paint,
            art,
            state,
            at.preview,
            "JIM:HqSkirmishPreviewMissing",
            scale,
        );
    } else {
        heading(paint, "JIM:HqSkirmish", command::PAGE_TITLE, 29.0);
        let rows = crate::ui::skirmish_shell::selected_player_rows(
            &state.frontend.skirmish_shell_state,
            state.frontend.scenario_catalog.shell_maps(),
        )
        .min(layout.shown_rows);
        let roster = command::roster_card(rows);
        let rules = command::rules_card(rows);
        for bounds in [roster, rules, command::MAP_CARD, command::PACE_CARD] {
            card(paint, bounds);
        }
        heading(
            paint,
            "JIM:HqSkirmishRoster",
            RectPx::new(55, 101, 635, 27),
            20.0,
        );
        heading(
            paint,
            "JIM:HqSkirmishRules",
            RectPx::new(55, rules.y + 3, 635, 26),
            19.0,
        );
        heading(
            paint,
            "JIM:HqSkirmishPace",
            RectPx::new(749, 436, 313, 30),
            19.0,
        );
        for row in layout.row_numbers.iter().take(rows).skip(1).step_by(2) {
            let margin = (5.0 * scale.factor()).round() as i32;
            let pane = scale.scale_rect(roster);
            let stripe = RectPx::new(pane.x + margin, row.y, pane.w - 2 * margin, row.h);
            paint.fill(stripe, 0.81, GROUND, 0.75);
        }
        let (_, mode, map) =
            text::skirmish_right_panel_label_strings(&state.frontend, &state.process_assets);
        for (value, id, pixels, bold, color) in [
            (
                mode,
                crate::ui::skirmish_shell::GAME_TYPE_STATIC,
                14.0,
                false,
                ACCENT,
            ),
            (
                map,
                crate::ui::skirmish_shell::MAP_LABEL_STATIC,
                21.0,
                true,
                TEXT,
            ),
        ] {
            paint.line(
                art,
                &value,
                layout.static_rect(id),
                style(pixels * scale.factor(), bold, TextAlign::Left, color, 0.60),
            );
        }
        empty_preview(
            paint,
            art,
            state,
            layout.map_preview,
            "JIM:HqSkirmishPreviewMissing",
            scale,
        );
    }
}

fn empty_preview(
    paint: &mut Paint,
    art: &HeadquartersArt,
    state: &AppState,
    bounds: RectPx,
    label: &str,
    scale: ShellScale,
) {
    if state.frontend.skirmish_preview_texture.is_none() {
        paint.framed(bounds, 0.75, INK, false);
        paint.line(
            art,
            &tr(label),
            inset(bounds, 9, 0),
            style(13.5 * scale.factor(), false, TextAlign::Center, MUTED, 0.70),
        );
    }
}

pub(super) fn render(
    state: &mut AppState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> SkirmishShellAction {
    let (changed, step) = crate::app::App::poll_random_map_generation(
        &mut state.frontend,
        &mut state.match_state.sim_runtime,
        &mut state.process_assets,
    );
    if let Some(step) = step {
        crate::app::App::apply_step(state, step);
    }
    if changed || state.frontend.random_map_generation.is_some() {
        state.platform.window.request_redraw();
    }
    shell_layout::sync_skirmish_wide(
        &state.renderer,
        &mut state.frontend,
        &state.persistence.options_profile,
    );
    let layout = shell_layout::skirmish_layout(&state.renderer, &state.frontend);
    let shell = &state.frontend.skirmish_shell_state;
    let chooser = shell
        .choose_map_modal
        .as_ref()
        .map(|_| shell_layout::choose_map_layout(&state.renderer, &state.frontend));
    let random_setup = shell
        .random_map_setup_modal
        .as_ref()
        .map(|_| shell_layout::random_map_setup_layout(&state.renderer, &state.frontend));
    let seeds_layout = shell.saved_seed_browser.as_ref().map(|browser| {
        shell_layout::saved_seed_layout(&state.renderer, &state.frontend, browser.mode)
    });
    let setups_layout = shell
        .setups_browser
        .as_ref()
        .map(|_| shell_layout::setups_layout(&state.renderer, &state.frontend));
    let options = shell.game_options;
    let validation = shell.validation_modal.clone();
    let chooser_prompt = shell
        .choose_map_modal
        .as_ref()
        .and_then(|modal| modal.message_box)
        .as_ref()
        .map(|prompt| shell_box::choose_map_prompt_shell_box(&state.process_assets, prompt));
    let primary_root = if seeds_layout.is_some() || setups_layout.is_some() {
        None
    } else if let Some(at) = &random_setup {
        let frontend = &mut state.frontend;
        let Some(modal) = &frontend.skirmish_shell_state.random_map_setup_modal else {
            return SkirmishShellAction::None;
        };
        let controller = &mut frontend.shell_controller;
        let root = random_map_page::sync_page(controller, modal, at);
        random_map_page::show_texts(controller, modal, false, &|key, fallback| {
            text::skirmish_ui_label(&state.process_assets, key, fallback)
        });
        root
    } else if let Some(at) = &chooser {
        if chooser_prompt.is_some() || preview_zoom::is_open(&state.frontend.preview_zoom) {
            state
                .frontend
                .shell_controller
                .root_in(choose_map_page::DIALOG)
        } else {
            sync_chooser(state, at)
        }
    } else if validation.is_none() {
        crate::app::App::sync_skirmish_page(
            &state.renderer,
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
        )
    } else {
        state
            .frontend
            .shell_controller
            .root_in(crate::ui::skirmish_shell::page::DIALOG)
    };
    let options_layout = options.map(|_| game_options::GameOptionsLayout::over(&layout));
    let options_root = options
        .as_ref()
        .zip(options_layout.as_ref())
        .and_then(|(open, at)| game_options::sync(&mut state.frontend.shell_controller, open, at));
    let screen = layout.screen;
    let viewport = layout.scale.window();
    for message in validation.iter().chain(chooser_prompt.iter()) {
        let parts = shell_box::skirmish_parts(message, (viewport.w, viewport.h));
        if chooser_prompt.is_some() {
            crate::app::App::raise_choose_map_prompt(
                &mut state.frontend.shell_controller,
                message.dialog,
            );
        }
        crate::ui::shell::menu_page::sync_box(
            &mut state.frontend.shell_controller,
            message,
            &parts,
        );
    }
    let preview_at = random_setup
        .as_ref()
        .map(|at| at.preview)
        .or_else(|| chooser.as_ref().map(|at| at.preview))
        .unwrap_or(layout.map_preview);
    preview::ensure_selected_preview_texture(
        &state.platform,
        &state.renderer,
        &mut state.frontend,
        &state.process_assets,
        &state.persistence,
        preview_at,
    );

    let zoom_is_open = preview_zoom::is_open(&state.frontend.preview_zoom);
    if zoom_is_open && state.frontend.skirmish_preview_texture.is_none() {
        preview_zoom::close(&state.platform.window, &mut state.frontend);
    }
    let briefing_box = RectPx::new(
        screen.x + 88,
        screen.y + screen.h - 148,
        (screen.w - 176).max(0),
        96,
    );
    let briefing = if zoom_is_open {
        let frontend = &state.frontend;
        frontend
            .skirmish_preview_texture
            .as_ref()
            .and_then(|preview| {
                preview
                    .briefing
                    .get_or_init(|| {
                        crate::app::map_library::briefing(
                            &state.platform,
                            frontend,
                            &state.process_assets,
                            preview.selected_map_idx,
                        )
                    })
                    .clone()
            })
            .filter(|_| {
                preview_zoom::shows_briefing(
                    &mut state.frontend,
                    &state.match_state.input,
                    briefing_box,
                )
            })
    } else {
        None
    };

    state.frontend.status_screen_drawn = true;
    let renderer = &state.renderer;
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return SkirmishShellAction::None;
    };
    let shell = &state.frontend.skirmish_shell_state;
    let gui = state.frontend.shell_controller.gui();
    let mut paint = Paint::default();
    let mut skins = Vec::new();
    let mut backdrop = vec![
        art.backdrop(
            if chooser.is_some() {
                Scene::Training
            } else {
                Scene::Skirmish
            },
            screen,
            1.0,
            0.95,
        ),
        art.panel(screen, 0.58, 0.91),
    ];
    scene_frame(
        &mut paint,
        art,
        state,
        &layout,
        chooser.as_ref(),
        random_setup.as_ref(),
        seeds_layout.is_some() || setups_layout.is_some(),
    );

    if let Some((browser, at)) = shell.saved_seed_browser.as_ref().zip(seeds_layout.as_ref()) {
        add_browser(browser, at, true, art, state, &mut paint, &mut skins);
    } else if let Some((browser, at)) = shell.setups_browser.as_ref().zip(setups_layout.as_ref()) {
        add_browser(browser, at, false, art, state, &mut paint, &mut skins);
    } else if let Some(root) = primary_root {
        if let Some((at, modal)) = random_setup
            .as_ref()
            .zip(shell.random_map_setup_modal.as_ref())
        {
            let rows = |id| {
                use crate::ui::skirmish_shell::{RandomMapSetupControl as C, SetupCombo};
                let field = match id {
                    0x405 => C::MapType0x405,
                    0x3EA => C::Time0x3ea,
                    0x407 => C::Theater0x407,
                    0x406 => C::Size0x406,
                    0x408 => C::Resources0x408,
                    _ => return None,
                };
                let items = modal.combo_items(SetupCombo::from_control(field)?);
                Some(
                    items
                        .iter()
                        .map(|item| {
                            (
                                text::skirmish_ui_label(&state.process_assets, item.key, item.fallback),
                                true,
                            )
                        })
                        .collect(),
                )
            };
            let urban_caption = |id| match id {
                5000 => Some(text::skirmish_ui_label(
                    &state.process_assets,
                    random_map_page::URBAN_AREAS_LABEL.0,
                    random_map_page::URBAN_AREAS_LABEL.1,
                )),
                id if id == i32::from(random_map_page::URBAN_CAPTION) => Some(String::new()),
                _ => None,
            };
            let page = PageUi {
                gui,
                root,
                scale: at.scale,
                primary: if modal.generated {
                    |id| id == 0x6c5
                } else {
                    |id| id == 0x620
                },
                rows: &rows,
                caption: &urban_caption,
            };
            add_page(&page, art, state, &mut paint, &mut skins, 0.50);
        } else if let Some((at, modal)) = chooser.as_ref().zip(shell.choose_map_modal.as_ref()) {
            let rows = |id| {
                let is_mode = id == 0x6eb;
                if !is_mode && id != i32::from(choose_map_page::MAP_LIST) {
                    return None;
                }
                Some(
                    text::choose_map_rows(
                        &state.frontend,
                        &state.process_assets,
                        modal,
                        at,
                        is_mode,
                    )
                    .into_iter()
                    .map(|(value, _)| (value, true))
                    .collect(),
                )
            };
            let caption = |id| match id {
                id if id == i32::from(choose_map_page::MAP_SEARCH) => {
                    Some(text::map_search_display(&state.platform.ime, &modal.search))
                }
                id if id == i32::from(choose_map_page::MAP_LIST) => {
                    text::choose_map_empty_text(modal).or_else(|| {
                        (modal.map_row_count() == 0 && !modal.search.is_empty())
                            .then(|| tr("JIM:HqSkirmishNoMatches"))
                    })
                }
                _ => None,
            };
            let page = PageUi {
                gui,
                root,
                scale: at.scale,
                primary: |id| id == 0x6c5,
                rows: &rows,
                caption: &caption,
            };
            add_page(&page, art, state, &mut paint, &mut skins, 0.50);
        } else {
            let labels =
                text::skirmish_labels(&state.frontend, &state.match_state, &state.process_assets);
            let rows = |id| {
                crate::ui::skirmish_shell::page::menu_rows(
                    shell,
                    state.frontend.scenario_catalog.shell_maps(),
                    &labels,
                    u16::try_from(id).ok()?,
                )
            };
            let caption = |id| {
                let edit = gui.find_id(root, id)?;
                if id == 0x6a0 && gui.focus() != Some(edit) {
                    let value = string(gui, edit);
                    if value == "[New Player]" {
                        return Some(tr("JIM:HqSkirmishNewPlayer"));
                    }
                }
                None
            };
            let page = PageUi {
                gui,
                root,
                scale: layout.scale,
                primary: |id| id == 0x617,
                rows: &rows,
                caption: &caption,
            };
            add_page(&page, art, state, &mut paint, &mut skins, 0.50);
        }
    }

    if let Some((at, root)) = options_layout.as_ref().zip(options_root) {
        paint.fill(screen, 0.33, INK, 0.67);
        paint.card(at.dialog, 0.32);
        let panel = |x, y, w, h| at.scale.scale_rect(RectPx::new(166 + x, 104 + y, w, h));
        paint.fill(panel(24, 64, 732, 1), 0.319, ACCENT, 0.81);
        for (label, x, y, size) in [
            ("JIM:HqSkirmishAdvancedRules", 24, 16, 28.0),
            ("JIM:HqSkirmishRules", 24, 77, 18.0),
            ("JIM:HqSkirmishEconomy", 402, 77, 18.0),
            ("JIM:HqSkirmishSandbox", 402, 233, 18.0),
        ] {
            paint.line(
                art,
                &tr(label),
                panel(x, y, 340, 38),
                style(size * at.scale.factor(), true, TextAlign::Left, TEXT, 0.253),
            );
        }
        if let Some(key) =
            game_options::hovered(gui).and_then(game_options::GameOptionsControl::status_help_key)
        {
            paint.text.extend(art.font.paragraph(
                &tr(key),
                panel(24, 378, 728, 44),
                style(
                    14.0 * at.scale.factor(),
                    false,
                    TextAlign::Left,
                    MUTED,
                    0.253,
                ),
            ));
        }
        let caption =
            |id| (id == game_options::GameOptionsControl::Ok.id()).then(|| tr("JIM:HqSkirmishOk"));
        let page = PageUi {
            gui,
            root,
            scale: at.scale,
            primary: |id| id == game_options::GameOptionsControl::Ok.id(),
            rows: &|_| None,
            caption: &caption,
        };
        add_page(&page, art, state, &mut paint, &mut skins, 0.30);
    }
    for message in validation.iter().chain(chooser_prompt.iter()) {
        add_message(
            message,
            &state.frontend.shell_controller,
            viewport,
            art,
            state,
            &mut paint,
            &mut skins,
        );
    }

    if let Some(preview) = state.frontend.skirmish_preview_texture.as_ref()
        && seeds_layout.is_none()
        && setups_layout.is_none()
    {
        let zoom = preview_zoom::is_open(&state.frontend.preview_zoom)
            && options.is_none()
            && validation.is_none()
            && chooser_prompt.is_none();
        let bounds = if zoom {
            inset(screen, 68, 45)
        } else {
            preview_at
        };
        let fitted = preview::aspect_fit_rect(bounds, preview.width, preview.height);
        let depth = if zoom { 0.13 } else { 0.73 };
        if zoom {
            paint.fill(screen, depth + 0.012, INK, 0.95);
        }
        paint.framed(bounds, depth + 0.003, INK, false);
        backdrop.push(shell_pass::TexturedDraw {
            texture: &preview.texture,
            instances: vec![quad(fitted, depth, [1.0; 3], 1.0)],
        });

        let entry = preview::preview_map_idx(&state.frontend)
            .and_then(|index| state.frontend.scenario_catalog.shell_maps().get(index));
        let random =
            random_setup.is_some() || entry.is_some_and(preview::is_random_map_sentinel_entry);
        let source = preview::start_marker_bounds(
            random.then(|| state.frontend.random_map_retention.generated_header()),
            entry.and_then(|map| map.preview_source_bounds.as_ref()),
        );
        if let Some(source) = source.as_ref() {
            let positions = preview::project_preview_start_positions(source, fitted);
            if preview::should_draw_start_marker_overlays(Some(fitted), &positions) {
                for (index, (x, y)) in positions.into_iter().enumerate() {
                    let label_at = RectPx::new(x - 11, y - 10, 22, 20);
                    paint.framed(label_at, depth - 0.008, GROUND, true);
                    paint.line(
                        art,
                        &(index + 1).to_string(),
                        label_at,
                        style(12.0, true, TextAlign::Center, TEXT, depth - 0.013),
                    );
                }
            }
        }
    }

    if let Some(briefing) = briefing {
        paint.framed(briefing_box, 0.075, GROUND, true);
        paint.text.extend(art.font.paragraph(
            &briefing,
            inset(briefing_box, 13, 10),
            style(
                14.0 * layout.scale.factor(),
                false,
                TextAlign::Left,
                TEXT,
                0.05,
            ),
        ));
    }
    backdrop.extend(skins);
    backdrop.push(shell_pass::TexturedDraw {
        texture: &renderer.status_screen_fill,
        instances: paint.shapes,
    });
    backdrop.push(shell_pass::TexturedDraw {
        texture: art.font.atlas(),
        instances: paint.text,
    });
    let backdrop = layers(backdrop);
    let view = destination.create_view(&Default::default());
    shell_pass::encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, &renderer.depth_view),
        "Headquarters Skirmish",
        &backdrop,
    );
    SkirmishShellAction::None
}

// 화면 합성 파이프라인은 깊이 검사없이 렌더하므로 모든 재료를 뒤에서 앞으로 그린다.
fn layers(draws: Vec<shell_pass::TexturedDraw<'_>>) -> Vec<shell_pass::TexturedDraw<'_>> {
    let mut layers: Vec<_> = draws
        .into_iter()
        .flat_map(|draw| {
            draw.instances
                .into_iter()
                .map(move |instance| (draw.texture, instance))
        })
        .collect();
    layers.sort_by(|(_, left), (_, right)| right.depth.total_cmp(&left.depth));
    let mut draws: Vec<shell_pass::TexturedDraw<'_>> = Vec::new();
    for (texture, instance) in layers {
        if let Some(draw) = draws
            .last_mut()
            .filter(|draw| std::ptr::eq(draw.texture, texture))
        {
            draw.instances.push(instance);
        } else {
            draws.push(shell_pass::TexturedDraw {
                texture,
                instances: vec![instance],
            });
        }
    }
    draws
}
