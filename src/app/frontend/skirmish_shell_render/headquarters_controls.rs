use jimao_gui::{Gui, NodeId, NodeKind, Prop, Value};

use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene};
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::ui::shell::geom::RectPx;

pub(in crate::app::frontend) const TEXT_RGB: [f32; 3] = [0.88, 0.93, 0.90];

pub(in crate::app::frontend) fn button_text(primary: bool) -> [f32; 3] {
    if primary {
        [0.04, 0.11, 0.09]
    } else {
        TEXT_RGB
    }
}

pub(in crate::app::frontend) fn button_tone(primary: bool) -> ButtonTone {
    if primary {
        ButtonTone::Primary
    } else {
        ButtonTone::Secondary
    }
}

pub(in crate::app::frontend) fn paint_page_art(
    art: &HeadquartersArt,
    scene: Scene,
    screen: RectPx,
    left_of_actions: i32,
    panel_depth: f32,
) -> [TexturedDraw<'_>; 3] {
    let left = left_of_actions.clamp(screen.x, screen.x + screen.w);
    let actions = RectPx::new(left, screen.y, screen.x + screen.w - left, screen.h);
    let inset = screen.h / 64;
    let content = RectPx::new(
        screen.x + inset,
        screen.y + inset,
        (left - screen.x - 2 * inset).max(0),
        (screen.h - 2 * inset).max(0),
    );
    [
        art.backdrop(scene, screen, 1.0, 0.00099),
        art.panel(actions, 0.95, panel_depth),
        art.panel(content, 0.77, panel_depth),
    ]
}

pub(in crate::app::frontend) fn paint_buttons<'a>(
    art: &'a HeadquartersArt,
    gui: &Gui,
    root: NodeId,
    tone: impl Fn(i32) -> Option<ButtonTone>,
    depth: f32,
) -> TexturedDraw<'a> {
    let mut buttons = Vec::new();
    let captured = crate::ui::shell::page::captured_in(gui, root);
    let focused = gui.focused_control();
    let hovered = gui.hovered();
    gui.tree().walk_visible(root, |node| {
        if gui.tree().kind(node).ok() != Some(NodeKind::Button) {
            return;
        }
        let (Some(id), Ok(rect)) = (gui.id_of(node), gui.tree().screen_rect(node)) else {
            return;
        };
        let Some(tone) = tone(id) else { return };
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let enabled = !matches!(gui.get(node, Prop::Enabled), Ok(Some(Value::Bool(false))));
        let button = if enabled { tone } else { ButtonTone::Secondary };
        let tint = if !enabled {
            [0.69, 0.72, 0.70]
        } else if captured == Some(node) {
            [0.71, 0.84, 0.79]
        } else if focused == Some(node) {
            [1.12, 1.41, 1.31]
        } else if hovered == Some(node) {
            [1.13, 1.22, 1.18]
        } else {
            [1.0; 3]
        };
        let inset = (rect.h / 14).min(rect.w / 4).min(3);
        let face = RectPx::new(
            rect.x + inset,
            rect.y + inset,
            rect.w - 2 * inset,
            rect.h - 2 * inset,
        );
        buttons.push((face, button, tint, if enabled { 1.0 } else { 0.70 }));
    });
    art.buttons(buttons, depth)
}
