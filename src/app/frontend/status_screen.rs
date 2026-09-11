use std::borrow::Cow;

use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

use jimao_gui::{DialogId, DialogKind, Gui, InputEvent, NodeKind, Prop, UiEvent, Value};

use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::{InputLayer, ScreenPage};
use crate::app::input::state::MatchInputState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::{App, AppState, BUILD_STAMP};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::text_engine::fonts::{BASELINE, CAP_HEIGHT};
use crate::ui::asset_import::AssetImport;
use crate::ui::pause_menu::{InGameMenuState, ModalOutcome};
use crate::ui::shell::geom::RectPx;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Quit,
    BackToMenu,
    Resume,
    Abort,
    Leave,
}

impl Action {
    fn label(self, process_assets: &ProcessAssets) -> Cow<'_, str> {
        let (key, fallback) = match self {
            Self::Quit => return crate::i18n::tr("JIM:Quit").into(),
            Self::BackToMenu => return crate::i18n::tr("JIM:BackToMenu").into(),
            Self::Resume => ("GUI:ResumeMission", "Resume Mission"),
            Self::Abort => ("GUI:AbortMission", "Abort Mission"),
            Self::Leave => ("GUI:Leave", "Quit"),
        };
        process_assets.csf_label(key, fallback).into()
    }

    fn cancels(self) -> bool {
        matches!(self, Self::Resume | Self::Quit | Self::BackToMenu)
    }

    fn commit(self, state: &mut AppState, event_loop: &ActiveEventLoop) {
        match self {
            Self::Quit => event_loop.exit(),
            Self::BackToMenu => App::leave_mission_result_screen(state),
            Self::Resume => App::enter_in_game_menu_state(
                &mut state.platform,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                InGameMenuState::Closed,
            ),
            Self::Abort => App::enter_in_game_menu_state(
                &mut state.platform,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                InGameMenuState::AbortConfirm,
            ),
            Self::Leave => App::apply_in_game_modal_outcome(
                &mut state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                ModalOutcome::LeaveMatch { destruct: false },
            ),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Buttons([Option<Action>; 2]);

impl Buttons {
    pub(crate) const NONE: Self = Self([None, None]);
    pub(crate) const QUIT: Self = Self([Some(Action::Quit), None]);
    pub(crate) const BACK_TO_MENU: Self = Self([Some(Action::BackToMenu), None]);
    pub(crate) const MISSING_MENU: Self = Self([Some(Action::Resume), Some(Action::Abort)]);
    pub(crate) const ABORT_CONFIRM: Self = Self([Some(Action::Leave), Some(Action::Resume)]);

    fn for_state(
        platform: &crate::app::PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        process_assets: &ProcessAssets,
        persistence: &crate::app::persistence::PersistenceState,
    ) -> Option<Self> {
        match crate::app::input::precedence::input_layer(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
        ) {
            InputLayer::Screen(ScreenPage::ResultCard) => Some(Self::BACK_TO_MENU),
            InputLayer::Screen(ScreenPage::InGameCard) => Some(
                if match_state.match_presentation.in_game_menu == InGameMenuState::AbortConfirm {
                    Self::ABORT_CONFIRM
                } else {
                    Self::MISSING_MENU
                },
            ),
            _ => None,
        }
    }

    fn actions(self) -> Vec<Action> {
        self.0.into_iter().flatten().collect()
    }
}

pub(crate) struct CardUi {
    gui: Gui,
    dialog: Option<DialogId>,

    built: Vec<(Action, RectPx)>,

    pointer: Option<(i32, i32)>,
    scroll: f32,
    max_scroll: f32,
}

impl Default for CardUi {
    fn default() -> Self {
        Self {
            gui: Gui::new(4),
            dialog: None,
            built: Vec::new(),
            pointer: None,
            scroll: 0.0,
            max_scroll: 0.0,
        }
    }
}

impl CardUi {
    pub(crate) fn reset_scroll(&mut self) {
        self.scroll = 0.0;
    }

    fn scroll_by(&mut self, delta: f32) {
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll);
    }

    fn sync(&mut self, actions: &[Action], layout: &CardLayout, cursor: (i32, i32)) {
        let wanted: Vec<(Action, RectPx)> = actions
            .iter()
            .copied()
            .zip(layout.button_rects(actions.len()))
            .collect();
        if self.dialog.is_none() || wanted != self.built {
            if let Some(dialog) = self.dialog.take() {
                let _ = self.gui.pop_dialog(dialog);
            }
            self.dialog = self.build(&wanted);
            if self
                .built
                .iter()
                .map(|(action, _)| action)
                .ne(wanted.iter().map(|(action, _)| action))
            {
                self.reset_scroll();
            }
            self.built = wanted;
            self.pointer = None;
        }
        if self.pointer != Some(cursor) {
            self.pointer = Some(cursor);
            let (x, y) = cursor;
            self.gui.input(InputEvent::PointerMove { x, y }, 0);
        }
    }

    fn build(&mut self, buttons: &[(Action, RectPx)]) -> Option<DialogId> {
        let root = self.gui.create(NodeKind::Dialog, None).ok()?;
        let mut nodes = Vec::with_capacity(buttons.len());
        for (_, rect) in buttons {
            let node = self.gui.create(NodeKind::Button, Some(root)).ok()?;
            let _ = self.gui.set(node, Prop::Rect, Value::Rect(*rect));

            let _ = self
                .gui
                .set(node, Prop::ReleaseActivates, Value::Bool(true));
            nodes.push(node);
        }
        let cancel = buttons
            .iter()
            .zip(&nodes)
            .find(|((action, _), _)| action.cancels())
            .map(|(_, node)| *node);
        for (node, prop) in [
            (nodes.first().copied(), Prop::Default),
            (cancel, Prop::Cancel),
        ] {
            let _ = node.map(|n| self.gui.set(n, prop, Value::Bool(true)));
        }
        self.gui.push_dialog(root, DialogKind::Page).ok()
    }

    fn index_of(&self, node: jimao_gui::NodeId) -> Option<usize> {
        let root = self.gui.dialog_root(self.dialog?)?;
        self.gui
            .tree()
            .children(root)
            .ok()?
            .iter()
            .position(|n| *n == node)
    }

    fn hovered(&self) -> Option<usize> {
        self.index_of(self.gui.hovered()?)
    }

    fn input(&mut self, event: InputEvent) -> Vec<Action> {
        self.gui.input(event, 0);
        self.gui
            .drain_events()
            .into_iter()
            .filter_map(|event| match event {
                UiEvent::Activated { node } => self.index_of(node),
                _ => None,
            })
            .filter_map(|index| self.built.get(index).map(|(action, _)| *action))
            .collect()
    }
}

pub(super) fn apply_import_events(asset_import: &mut AssetImport) {
    use crate::util::import_status::ImportEvent;
    for event in crate::util::import_status::drain() {
        match event {
            ImportEvent::Started => asset_import.start_copy(None),
            ImportEvent::Progress(bytes) => asset_import.advance_copy(bytes),
            ImportEvent::Done(path) => asset_import.finish_copy(path),
            ImportEvent::Failed(reason) => asset_import.fail(reason),
            ImportEvent::Cancelled => asset_import.close(),
        }
    }
}

const FRAME_RED: [f32; 3] = [1.0, 0.0, 0.0];
const FRAME_BLACK: [f32; 3] = [0.0, 0.0, 0.0];

const RULE_DIM_RED: [f32; 3] = [0.62, 0.0, 0.0];

const FIELD_RED: [u8; 3] = [0xCE, 0x00, 0x00];
const TEXT_YELLOW: [f32; 3] = [1.0, 1.0, 0.0];

const TEXT_DIM: [f32; 3] = [0.62, 0.62, 0.0];

const GLOW_DEPTH: f32 = 0.3;
const SHAPE_DEPTH: f32 = 0.2;
const TYPE_DEPTH: f32 = 0.1;

const GRADIENT_TEXELS: u32 = 256;

struct CardLayout {
    scale: f32,
    width: i32,
    height: i32,
    margin: i32,
    pad: i32,
    title_cap: f32,
    body_cap: f32,
    small_cap: f32,
    button_w: i32,
    button_h: i32,
    button_y: i32,
}

impl CardLayout {
    fn new(width: u32, height: u32) -> Self {
        let width = width.min(i32::MAX as u32) as i32;
        let height = height.min(i32::MAX as u32) as i32;

        let scale = (height as f32 / 480.0).max(1.0);
        let px = |value: f32| (value * scale).round() as i32;
        let margin = px(12.0).max(2);
        let button_h = px(26.0).max(12);
        Self {
            scale,
            width,
            height,
            margin,
            pad: margin + px(26.0),

            title_cap: (18.0 * scale).round().max(9.0),
            body_cap: (10.0 * scale).round().max(7.0),
            small_cap: (9.0 * scale).round().max(6.0),
            button_w: px(118.0).max(48),
            button_h,
            button_y: height - margin - px(22.0) - button_h,
        }
    }

    fn button_rects(&self, count: usize) -> Vec<RectPx> {
        if count == 0 {
            return Vec::new();
        }
        let gap = (12.0 * self.scale).round() as i32;
        let total = self.button_w * count as i32 + gap * (count as i32 - 1);
        let x = (self.width - total).max(0) / 2;
        (0..count)
            .map(|index| {
                RectPx::new(
                    x + index as i32 * (self.button_w + gap),
                    self.button_y,
                    self.button_w,
                    self.button_h,
                )
            })
            .collect()
    }
}

pub(crate) fn build_button_glow(gpu: &GpuContext, batch: &BatchRenderer) -> BatchTexture {
    let size = GRADIENT_TEXELS;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let radius = (dx * dx + dy * dy).sqrt().min(1.0);

            let glow = (1.0 - radius).powf(1.6);
            let index = ((y * size + x) * 4) as usize;
            rgba[index] = (FIELD_RED[0] as f32 * glow).round() as u8;
            rgba[index + 1] = (FIELD_RED[1] as f32 * glow).round() as u8;
            rgba[index + 2] = (FIELD_RED[2] as f32 * glow).round() as u8;
            rgba[index + 3] = 255;
        }
    }
    batch.create_texture(gpu, &rgba, size, size)
}

pub(crate) fn handle_event(
    state: &mut AppState,
    event: &WindowEvent,
    event_loop: &ActiveEventLoop,
) -> bool {
    let Some(buttons) = Buttons::for_state(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.process_assets,
        &state.persistence,
    ) else {
        return false;
    };
    let input = match event {
        WindowEvent::CursorMoved { position, .. } => {
            crate::app::state::set_cursor_from_window(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state.input,
                position.x as f32,
                position.y as f32,
            );
            None
        }
        WindowEvent::MouseInput {
            state: pressed,
            button: MouseButton::Left,
            ..
        } => {
            let (x, y) = state
                .match_state
                .input
                .window_cursor_position(state.renderer.tactical_zoom(&state.frontend.screen));
            let (x, y) = (x as i32, y as i32);
            Some(match pressed {
                ElementState::Pressed => InputEvent::PointerDown {
                    x,
                    y,
                    button: jimao_gui::MouseButton::Left,
                },
                ElementState::Released => InputEvent::PointerUp {
                    x,
                    y,
                    button: jimao_gui::MouseButton::Left,
                },
            })
        }
        WindowEvent::KeyboardInput { event, .. } => {
            if !event.state.is_pressed() {
                return true;
            }
            match event.physical_key {
                PhysicalKey::Code(code @ (KeyCode::PageUp | KeyCode::PageDown)) => {
                    let step = (state.renderer.gpu.config.height as f32 * 0.5).max(1.0);
                    let delta = if code == KeyCode::PageUp { -step } else { step };
                    state.frontend.status_card.scroll_by(delta);
                    None
                }
                PhysicalKey::Code(code) if !event.repeat => {
                    crate::ui::shell::controller::gui_key(code, false).map(InputEvent::Key)
                }
                _ => None,
            }
        }
        WindowEvent::MouseWheel { delta, .. } => {
            let scroll = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y * 36.0,
                MouseScrollDelta::PixelDelta(position) => position.y as f32,
            };
            state.frontend.status_card.scroll_by(-scroll);
            None
        }
        WindowEvent::MouseInput { .. } => return true,

        _ => return false,
    };
    let layout = CardLayout::new(
        state.renderer.gpu.config.width,
        state.renderer.gpu.config.height,
    );
    let (x, y) = state
        .match_state
        .input
        .window_cursor_position(state.renderer.tactical_zoom(&state.frontend.screen));
    let card = &mut state.frontend.status_card;
    card.sync(&buttons.actions(), &layout, (x as i32, y as i32));
    let activated = input.map_or_else(Vec::new, |input| card.input(input));
    for action in activated {
        action.commit(state, event_loop);
    }
    state.platform.window.request_redraw();
    true
}

fn push_rect(out: &mut Vec<SpriteInstance>, rect: RectPx, color: [f32; 3]) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    out.push(SpriteInstance {
        position: [rect.x as f32, rect.y as f32],
        size: [rect.w as f32, rect.h as f32],
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        depth: SHAPE_DEPTH,
        tint: color,
        alpha: 1.0,
        ..Default::default()
    });
}

fn push_frame(out: &mut Vec<SpriteInstance>, rect: RectPx, thickness: i32, color: [f32; 3]) {
    let thickness = thickness.max(1);
    push_rect(out, RectPx::new(rect.x, rect.y, rect.w, thickness), color);
    push_rect(
        out,
        RectPx::new(rect.x, rect.y + rect.h - thickness, rect.w, thickness),
        color,
    );
    push_rect(out, RectPx::new(rect.x, rect.y, thickness, rect.h), color);
    push_rect(
        out,
        RectPx::new(rect.x + rect.w - thickness, rect.y, thickness, rect.h),
        color,
    );
}

#[derive(Clone, Copy)]
struct CardType {
    scale: f32,
    gap: f32,
}

impl CardType {
    fn new(cap_px: f32, gap: f32) -> Self {
        Self {
            scale: (cap_px / CAP_HEIGHT).round().max(1.0),
            gap,
        }
    }

    fn cap_px(self) -> f32 {
        CAP_HEIGHT * self.scale
    }

    fn line_px(self, font: &BitFont) -> f32 {
        (font.cell_height() * self.scale + self.gap).round()
    }

    fn text_width(self, font: &BitFont, text: &str) -> f32 {
        font.text_width(text) as f32 * self.scale
    }

    fn fitting(self, font: &BitFont, texts: &[String], max_width: f32) -> Self {
        let widest = texts.iter().map(|text| font.text_width(text)).max();
        let fits = (max_width / widest.unwrap_or(0).max(1) as f32).floor();
        Self {
            scale: self.scale.min(fits).max(1.0),
            ..self
        }
    }

    fn wrap(self, font: &BitFont, text: &str, max_width: f32) -> Vec<String> {
        font.wrap_layout(text, (max_width / self.scale).max(1.0) as u32)
            .line_texts(text)
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    fn push_text(
        self,
        font: &BitFont,
        out: &mut Vec<SpriteInstance>,
        text: &str,
        x: f32,
        baseline: f32,
        tint: [f32; 3],
    ) {
        out.extend(font.build_text(
            text,
            x.round(),
            (baseline - BASELINE * self.scale).round(),
            self.scale,
            TYPE_DEPTH,
            tint,
            [0.0; 2],
        ));
    }
}

pub(crate) fn render_result(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    input: &MatchInputState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    title: &str,
    detail: &str,
) {
    use super::debrief::{Debrief, TEXT};
    let Some(art) = &renderer.headquarters_art else {
        return;
    };
    let layout = CardLayout::new(renderer.gpu.config.width, renderer.gpu.config.height);
    let actions = Buttons::BACK_TO_MENU.actions();
    let (x, y) = input.window_cursor_position(renderer.tactical_zoom(&frontend.screen));
    frontend.status_card.sync(&actions, &layout, (x as i32, y as i32));
    frontend.status_screen_drawn = true;

    let mut page = Debrief::new(&renderer.gpu, art, title);
    if !detail.is_empty() {
        page.panel(page.at(70, 166, 820, 315), 0.83);
        page.paragraph(detail, page.at(92, 189, 776, 270), 20.0, TEXT);
    }
    if let Some(bounds) = layout.button_rects(actions.len()).first() {
        page.button(*bounds, &crate::i18n::tr("JIM:BackToMenu"), true, false, frontend.status_card.hovered() == Some(0), true);
    }
    page.encode(renderer, encoder, destination);
}

pub(crate) fn render(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    input: &MatchInputState,
    process_assets: &ProcessAssets,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    title: &str,
    detail: &str,
    buttons: Buttons,
) {
    apply_import_events(&mut frontend.asset_import);
    frontend.status_screen_drawn = true;

    let title = title.to_uppercase();
    let layout = CardLayout::new(renderer.gpu.config.width, renderer.gpu.config.height);
    let actions = buttons.actions();
    let labels: Vec<String> = actions
        .iter()
        .map(|action| action.label(process_assets).to_uppercase())
        .collect();
    let (cursor_x, cursor_y) =
        input.window_cursor_position(renderer.tactical_zoom(&frontend.screen));
    let card = &mut frontend.status_card;
    card.sync(&actions, &layout, (cursor_x as i32, cursor_y as i32));
    let hovered = card.hovered();
    let button_rects = layout.button_rects(actions.len());
    let thickness = (layout.scale.round() as i32).max(1);

    let mut shapes: Vec<SpriteInstance> = Vec::new();

    let mut glows: Vec<SpriteInstance> = Vec::new();
    for (index, rect) in button_rects.iter().enumerate() {
        let hovered = hovered == Some(index);
        glows.push(SpriteInstance {
            position: [rect.x as f32, rect.y as f32],
            size: [rect.w as f32, rect.h as f32],
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            depth: GLOW_DEPTH,
            tint: if hovered {
                [1.35, 1.35, 1.35]
            } else {
                [1.0; 3]
            },
            alpha: 1.0,
            ..Default::default()
        });

        for (ring, color) in [FRAME_BLACK, FRAME_RED, FRAME_BLACK]
            .into_iter()
            .enumerate()
        {
            let inset = thickness * ring as i32;
            let ring = RectPx::new(
                rect.x + inset,
                rect.y + inset,
                rect.w - inset * 2,
                rect.h - inset * 2,
            );
            push_frame(&mut shapes, ring, thickness, color);
        }
    }

    let gpu = &renderer.gpu;
    let batch = &renderer.batch_renderer;
    let inner_w = (layout.width - layout.pad * 2) as f32;

    let gap_for = |cap: f32| (cap * 0.5).round();
    let heading = CardType::new(layout.title_cap, gap_for(layout.title_cap));
    let body = CardType::new(layout.body_cap, gap_for(layout.body_cap));
    let small = CardType::new(layout.small_cap, gap_for(layout.small_cap));
    let stamp_cap = (layout.small_cap * 0.9).max(7.0);
    let stamp = CardType::new(stamp_cap, gap_for(stamp_cap));

    let text = {
        let font = &renderer.bit_font;
        let mut text = Vec::new();
        let baseline = layout.pad as f32 + heading.cap_px() + 2.0 * layout.scale;
        heading.push_text(
            font,
            &mut text,
            &title,
            layout.pad as f32,
            baseline,
            TEXT_YELLOW,
        );

        let rule_y = (baseline + (10.0 * layout.scale).round()) as i32;
        push_rect(
            &mut shapes,
            RectPx::new(
                layout.pad,
                rule_y,
                (layout.width - layout.pad * 2).max(1),
                thickness,
            ),
            FRAME_RED,
        );
        let sub_rule_y = rule_y + (8.0 * layout.scale).round() as i32;
        push_rect(
            &mut shapes,
            RectPx::new(
                layout.pad,
                sub_rule_y,
                ((layout.width - layout.pad * 2) as f32 * 0.34).round() as i32,
                thickness,
            ),
            RULE_DIM_RED,
        );

        let footer = (layout.button_y as f32 - 14.0 * layout.scale).max(0.0);
        let area_top = sub_rule_y as f32 + (20.0 * layout.scale).round();

        let list_indent = |face: CardType, paragraph: &str| {
            let mut chars = paragraph.chars();
            match (chars.next(), chars.next()) {
                (Some(first), Some('.')) if first.is_ascii_digit() => face.text_width(font, "1. "),
                _ => 0.0,
            }
        };

        struct Planned {
            first: bool,
            indent: f32,
            lines: Vec<String>,
        }
        let mut planned: Vec<Planned> = Vec::new();
        let mut block_height = 0.0f32;
        let mut first = true;
        for paragraph in detail.split('\n') {
            if paragraph.trim().is_empty() {
                planned.push(Planned {
                    first,
                    indent: 0.0,
                    lines: Vec::new(),
                });
                block_height += (body.cap_px() * 0.85).round().max(3.0);
                first = false;
                continue;
            }
            let face = if first { body } else { small };
            let indent = list_indent(face, paragraph);
            let lines = face.wrap(font, paragraph, inner_w - indent);
            if !first {
                block_height += (face.cap_px() * 0.45).round().max(2.0);
            }
            block_height += lines.len() as f32 * face.line_px(font);
            planned.push(Planned {
                first,
                indent,
                lines,
            });
            first = false;
        }
        let scrollable = block_height > footer - area_top;
        let body_bottom = if scrollable {
            footer - small.line_px(font)
        } else {
            footer
        };
        card.max_scroll = (block_height - (body_bottom - area_top)).max(0.0);
        card.scroll_by(0.0);
        let slack = (body_bottom - area_top - block_height).max(0.0);
        let mut boundary = area_top + slack * 0.45 - card.scroll;

        for paragraph in planned {
            let face = if paragraph.first { body } else { small };
            if paragraph.lines.is_empty() {
                boundary += (body.cap_px() * 0.85).round().max(3.0);
                continue;
            }
            if !paragraph.first {
                boundary += (face.cap_px() * 0.45).round().max(2.0);
            }
            for (index, line) in paragraph.lines.iter().enumerate() {
                let baseline = boundary + face.cap_px();
                if boundary >= area_top && baseline <= body_bottom {
                    let x = layout.pad as f32 + if index == 0 { 0.0 } else { paragraph.indent };
                    face.push_text(font, &mut text, line, x, baseline, TEXT_YELLOW);
                }
                boundary += face.line_px(font);
            }
        }
        if scrollable && footer > area_top {
            let hint = crate::i18n::tr("JIM:StatusScrollHint");
            let fit = font.fit_line(&hint, (inner_w / small.scale).max(1.0) as u32);
            font.fitted(fit, |font| {
                small.push_text(font, &mut text, &hint, layout.pad as f32, footer, TEXT_DIM);
            });
        }

        let room = layout.button_w as f32 - 8.0 * layout.scale;
        let face = body.fitting(font, &labels, room);
        for (rect, label) in button_rects.iter().zip(&labels) {
            let fit = font.fit_line(label, (room / face.scale) as u32);
            font.fitted(fit, |font| {
                let width = face.text_width(font, label);
                face.push_text(
                    font,
                    &mut text,
                    label,
                    rect.x as f32 + (rect.w as f32 - width) / 2.0,
                    rect.y as f32 + (rect.h as f32 + face.cap_px()) / 2.0,
                    TEXT_YELLOW,
                );
            });
        }

        let width = stamp.text_width(font, BUILD_STAMP);
        stamp.push_text(
            font,
            &mut text,
            BUILD_STAMP,
            layout.width as f32 - layout.pad as f32 - width,
            layout.height as f32 - layout.margin as f32 - (12.0 * layout.scale),
            TEXT_DIM,
        );
        text
    };

    let draws = [
        TexturedDraw {
            texture: &renderer.status_card_glow,
            instances: glows,
        },
        TexturedDraw {
            texture: &renderer.status_screen_fill,
            instances: shapes,
        },
        TexturedDraw {
            texture: renderer.bit_font.atlas(),
            instances: text,
        },
    ];
    let targets = (view, &renderer.depth_view);
    encode_sprite_pass(gpu, batch, encoder, targets, "Utility status card", &draws);
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use jimao_gui::Key;

    #[test]
    fn buttons_are_centred_and_never_overlap() {
        let layout = CardLayout::new(1280, 720);
        let one = layout.button_rects(1);
        assert_eq!(one.len(), 1);
        let centre = one[0].x + one[0].w / 2;
        assert!((centre - layout.width / 2).abs() <= 1, "{centre}");

        let two = layout.button_rects(2);
        assert_eq!(two.len(), 2);
        assert!(two[0].x + two[0].w <= two[1].x);
        let span = two[1].x + two[1].w - two[0].x;
        assert!((two[0].x + span / 2 - layout.width / 2).abs() <= 1);
    }

    #[test]
    fn card_buttons_take_hover_clicks_and_enter_escape_from_the_gui() {
        let layout = CardLayout::new(800, 600);
        let actions = [Action::Leave, Action::Resume];
        let [leave, resume] = layout.button_rects(2)[..] else {
            unreachable!()
        };
        let mut card = CardUi::default();

        card.sync(&actions, &layout, (resume.x + 1, resume.y + 1));
        assert_eq!(card.hovered(), Some(1));
        assert_eq!(card.input(InputEvent::Key(Key::Enter)), [Action::Leave]);
        assert_eq!(card.input(InputEvent::Key(Key::Escape)), [Action::Resume]);
        let (x, y) = (leave.x + 2, leave.y + 2);
        card.sync(&actions, &layout, (x, y));
        let button = jimao_gui::MouseButton::Left;
        assert!(
            card.input(InputEvent::PointerDown { x, y, button })
                .is_empty()
        );
        assert_eq!(
            card.input(InputEvent::PointerUp { x, y, button }),
            [Action::Leave]
        );

        assert!(
            card.input(InputEvent::PointerDown { x: 1, y: 1, button })
                .is_empty()
        );
        let (x, y) = (resume.x + 2, resume.y + 2);
        card.sync(&actions, &layout, (x, y));
        assert_eq!(
            card.input(InputEvent::PointerUp { x, y, button }),
            [Action::Resume]
        );
    }

    #[test]
    fn card_scales_with_the_window_height() {
        let small = CardLayout::new(640, 480);
        let large = CardLayout::new(1280, 960);
        assert!(large.title_cap > small.title_cap);
        assert!(large.pad > small.pad);

        assert_eq!(small.title_cap, 18.0);
        assert_eq!(small.body_cap, 10.0);
    }

    #[test]
    fn buttons_sit_clear_of_the_frame() {
        let layout = CardLayout::new(1920, 1080);
        for rect in layout.button_rects(2) {
            assert!(rect.y + rect.h <= layout.height - layout.margin);
            assert!(rect.x >= layout.margin);
        }
    }

    #[test]
    fn labels_take_the_largest_whole_scale_that_fits() {
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'W'), 9)], 4);
        let labels = ["WWWWWWWWWW".to_owned()];
        let body = CardType {
            scale: 3.0,
            gap: 0.0,
        };
        assert_eq!(body.fitting(&font, &labels, 300.0).scale, 3.0);
        assert_eq!(body.fitting(&font, &labels, 299.0).scale, 2.0);
        assert_eq!(body.fitting(&font, &labels, 50.0).scale, 1.0);
    }

    #[test]
    fn button_labels_fit_inside_their_panels() {
        for (width, height) in [(640u32, 480u32), (800, 600), (1920, 1080), (2560, 1440)] {
            let layout = CardLayout::new(width, height);
            let rect = layout.button_rects(1)[0];
            assert!(layout.body_cap < rect.h as f32, "{width}x{height}");

            let budget = rect.w as f32 - 4.0 * layout.scale;
            assert!(
                layout.body_cap * 0.6 * 6.0 <= budget,
                "{width}x{height}: label {} vs panel {budget}",
                layout.body_cap * 0.6 * 6.0
            );
        }
    }
}
