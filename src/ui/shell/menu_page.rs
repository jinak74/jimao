use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

use super::controller::DialogController;
use super::descriptor::{
    AnchorRule, BACK_BUTTON, BUTTON, DialogResourceId, HEADING_ANCHOR, MONITOR_ANCHOR,
};
use super::geom::{
    RectPx, RightPanelRects, SHELL_BASE_H, SHELL_BASE_W, ScaledRects, ShellScale, center_offset,
    lower_strip_rect, right_panel_rects,
};
use super::layout::Placer;
use crate::ui::main_menu_shell::{
    MainMenuMovieBase, movie_base_for_responsive_width, movie_base_for_screen_width,
};

const RA2TS_L_W: i32 = 632;
const RA2TS_L_H: i32 = 570;
const RA2TS_S_W: i32 = 472;
const RA2TS_S_H: i32 = 450;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPageButtonSpec {

    pub id: u16,

    pub dlu_top: i32,

    pub csf_key: &'static str,

    pub tooltip_key: &'static str,

    pub result: Option<i32>,
}

impl MenuPageButtonSpec {

    pub const fn new(
        id: u16,
        dlu_top: i32,
        csf_key: &'static str,
        tooltip_key: &'static str,
    ) -> Self {
        Self {
            id,
            dlu_top,
            csf_key,
            tooltip_key,
            result: None,
        }
    }

    pub(crate) fn node(&self) -> NodeSpec {
        NodeSpec::new(NodeKind::Button)
            .id(i32::from(self.id))
            .label(self.csf_key)
            .tooltip(self.tooltip_key)
    }

    pub const fn at(self, dlu_top: i32) -> Self {
        Self { dlu_top, ..self }
    }

    pub const fn returning(self, result: i32) -> Self {
        Self {
            result: Some(result),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPageSpec {
    pub dialog: DialogResourceId,

    pub title_key: &'static str,

    pub stacked: &'static [MenuPageButtonSpec],

    pub back: MenuPageButtonSpec,
}

impl MenuPageSpec {

    pub fn buttons(&self) -> impl Iterator<Item = &MenuPageButtonSpec> {
        self.stacked.iter().chain(std::iter::once(&self.back))
    }

    pub fn button(&self, id: u16) -> Option<&MenuPageButtonSpec> {
        self.buttons().find(|button| button.id == id)
    }

    pub fn nodes(&self) -> NodeSpec {
        NodeSpec::new(NodeKind::Dialog).children(self.buttons().map(MenuPageButtonSpec::node))
    }
}

pub fn hover_target(id: u16, help_key: &str) -> NodeSpec {
    NodeSpec::new(NodeKind::Button)
        .id(i32::from(id))
        .tooltip(help_key)
        .with(Prop::Enabled, Value::Bool(false))
}

pub fn sync_nodes(
    controller: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    enabled: &[(u16, bool)],
) {
    let Some(root) = controller.root_in(dialog) else {
        return;
    };
    let gui = controller.gui_mut();
    super::page::ensure_built(gui, root, nodes);
    super::page::sync_rects(gui, root, rect_of);
    for &(id, on) in enabled {
        super::page::set(gui, root, id, Prop::Enabled, Value::Bool(on));
    }
}

pub fn sync_box(
    controller: &mut DialogController,
    shell_box: &super::modal::ShellBox,
    parts: &super::modal::BoxParts,
) -> Option<jimao_gui::NodeId> {
    let root = controller.root_in(shell_box.dialog)?;
    let gui = controller.gui_mut();
    super::page::ensure_built(gui, root, || shell_box.nodes());
    shell_box.sync(gui, root, parts);
    Some(root)
}

pub fn pressed_id(controller: &DialogController, dialog: DialogResourceId) -> Option<u16> {
    node_id(controller, controller.pressed_node_in(dialog))
}

pub fn hovered_id(controller: &DialogController, dialog: DialogResourceId) -> Option<u16> {
    node_id(controller, controller.hovered_node_in(dialog))
}

fn node_id(controller: &DialogController, node: Option<jimao_gui::NodeId>) -> Option<u16> {
    u16::try_from(controller.gui().id_of(node?)?).ok()
}

pub fn hovered_help(controller: &DialogController, dialog: DialogResourceId) -> Option<String> {
    let gui = controller.gui();
    let held = controller
        .pressed_node_in(dialog)
        .filter(|node| gui.tree().kind(*node) == Ok(NodeKind::Trackbar));
    super::page::hovered_help(gui, held.or(controller.hovered_node_in(dialog)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPageButtonRect {
    pub id: u16,
    pub rect: RectPx,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuPageLayout {

    pub scale: ShellScale,
    pub screen: RectPx,
    pub movie_base: MainMenuMovieBase,
    pub movie: RectPx,

    pub title: RectPx,

    pub warning_monitor: RectPx,
    pub status_help: RectPx,

    pub buttons: Vec<MenuPageButtonRect>,
    pub right_panel: RightPanelRects,
    pub lower_strip: RectPx,
}

fn movie_origin(screen_w: i32, screen_h: i32) -> (i32, i32) {
    (
        center_offset(screen_w, SHELL_BASE_W),
        center_offset(screen_h, SHELL_BASE_H),
    )
}

pub fn compute_layout(spec: &MenuPageSpec, screen_w: u32, screen_h: u32) -> MenuPageLayout {
    let screen_w = screen_w as i32;
    let screen_h = screen_h as i32;
    let movie_base = movie_base_for_screen_width(screen_w as u32);
    let (movie_x, movie_y) = movie_origin(screen_w, screen_h);
    let (movie_w, movie_h) = match movie_base {
        MainMenuMovieBase::Ra2tsS => (RA2TS_S_W, RA2TS_S_H),
        MainMenuMovieBase::Ra2tsL => (RA2TS_L_W, RA2TS_L_H),
    };
    let place = Placer::new(screen_w, screen_h);
    let stacked = spec.stacked.iter().map(|button| MenuPageButtonRect {
        id: button.id,
        rect: place.at(BUTTON, 425, button.dlu_top, 108, 23),
    });
    let back = MenuPageButtonRect {
        id: spec.back.id,
        rect: place.rule(BACK_BUTTON),
    };

    MenuPageLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        movie_base,
        movie: RectPx::new(movie_x, movie_y, movie_w, movie_h),

        title: place.at(HEADING_ANCHOR, 425, 1, 108, 10),
        warning_monitor: place.at(MONITOR_ANCHOR, 447, 29, 61, 33),
        status_help: place.at(AnchorRule::StatusLine, 2, 355, 303, 12),
        buttons: stacked.chain(std::iter::once(back)).collect(),
        right_panel: right_panel_rects(screen_w, screen_h),
        lower_strip: lower_strip_rect(screen_w, screen_h),
    }
}

impl MenuPageLayout {

    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    pub fn wide_shift(&self) -> i32 {
        let spare = self.scale.dialog_rect().x as f32 / self.scale.factor();
        spare.floor() as i32 / 2
    }

    pub fn widened(mut self) -> Self {
        self.status_help.x -= self.scale.dialog_rect().x;
        self.lower_strip.x = 0;
        self.lower_strip.w = self.right_panel.top.x;
        self
    }

    pub fn wide_shifted(&self, rect: RectPx) -> RectPx {
        let moved = self.wide_content(self.scale.base_rect(rect));
        RectPx {
            y: rect.y,
            h: rect.h,
            ..moved
        }
    }

    pub fn wide_content(&self, rect: RectPx) -> RectPx {
        self.scale.scale_rect(RectPx {
            x: rect.x - self.wide_shift(),
            ..rect
        })
    }

    pub fn button_rect(&self, id: u16) -> Option<RectPx> {
        self.buttons
            .iter()
            .find(|button| button.id == id)
            .map(|button| button.rect)
    }

    fn scaled_to(mut self, scale: ShellScale) -> Self {
        let screen = scale.window();
        self.scale = scale;
        self.screen = screen;
        self.movie_base = movie_base_for_responsive_width(screen.w as u32);
        self.movie = scale.scale_rect(self.movie);
        self.title = scale.scale_rect(self.title);
        self.warning_monitor = scale.scale_rect(self.warning_monitor);
        self.status_help = scale.scale_rect(self.status_help);
        self.lower_strip = scale.scale_rect(self.lower_strip);
        self.right_panel = self.right_panel.scaled(scale);
        self.buttons = self.buttons.scaled_rects(scale);
        self
    }
}

jimao_gui::scaled_rects!(MenuPageButtonRect { rect; keep: id });

impl ScaledRects for MenuPageLayout {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        self.clone().scaled_to(scale)
    }
}

pub fn compute_responsive_layout(
    spec: &MenuPageSpec,
    screen_w: u32,
    screen_h: u32,
) -> MenuPageLayout {
    compute_layout_on(
        spec,
        crate::ui::shell::geom::shell_scale(screen_w as i32, screen_h as i32),
    )
}

pub fn compute_wide_layout(
    spec: &MenuPageSpec,
    screen_w: u32,
    screen_h: u32,
) -> Option<MenuPageLayout> {
    let docked = wide_scale(screen_w as i32, screen_h as i32)?;
    let movie = compute_responsive_layout(spec, screen_w, screen_h).movie;
    let mut layout = compute_layout_on(spec, docked).widened();
    layout.movie = movie;
    Some(layout)
}

pub fn wide_scale(screen_w: i32, screen_h: i32) -> Option<ShellScale> {
    let docked = crate::ui::shell::geom::shell_scale(screen_w, screen_h).anchored_right();
    (docked.dialog_rect().x > 0).then_some(docked)
}

pub fn compute_layout_for(
    spec: &MenuPageSpec,
    scale: ShellScale,
    screen_w: i32,
    screen_h: i32,
) -> MenuPageLayout {
    if scale.is_unscaled() {
        compute_layout(spec, screen_w as u32, screen_h as u32)
    } else {
        compute_layout_on(spec, scale)
    }
}

pub fn compute_layout_on(spec: &MenuPageSpec, scale: ShellScale) -> MenuPageLayout {
    compute_layout(spec, SHELL_BASE_W as u32, SHELL_BASE_H as u32).scaled_to(scale)
}
