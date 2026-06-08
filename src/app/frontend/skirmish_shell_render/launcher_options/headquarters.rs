use jimao_gui::Prop;

use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::i18n::tr;
use crate::ui::main_menu_dialogs::options::shell::{Control, LauncherOptionsLayout, PageLabel};
use crate::ui::main_menu_dialogs::options::{Category, LauncherButton, LauncherParentResult, OptionsDialogState};
use crate::ui::shell::geom::{RectPx, ShellAlign};

use super::surface::{ACCENT, MUTED, Surface, WHITE, integer, text};

pub(in crate::app::frontend::skirmish_shell_render) fn paint_options(
    paint: &mut Surface<'_>,
    dialog: &OptionsDialogState,
    layout: &LauncherOptionsLayout,
) {
    let (gui, root) = dialog.shell_gui();
    gui.tree().walk_visible(root, |node| {
        let Some(control) = gui.id_of(node).and_then(|id| dialog.shell_control(id)) else { return; };
        let Ok(rect) = gui.tree().screen_rect(node) else { return; };
        let label = text(gui, node);
        match control {
            Control::Label(kind) => {
                let flags = integer(gui, node, Prop::Align, 0);
                let align = if flags & i32::from(ShellAlign::H_CENTER.0) != 0 {
                    TextAlign::Center
                } else if flags & i32::from(ShellAlign::H_RIGHT.0) != 0 {
                    TextAlign::Right
                } else {
                    TextAlign::Left
                };
                let heading = matches!(kind, PageLabel::Heading | PageLabel::Section(_));
                let color = match kind {
                    PageLabel::Heading | PageLabel::Section(_) => ACCENT,
                    PageLabel::Step(_) => MUTED,
                    _ => WHITE,
                };
                paint.line(label, rect, paint.font_size * if heading { 1.15 } else { 1.0 }, color, heading, align);
            }
            Control::Button(button) => {
                let back = matches!(button, LauncherButton::Exit(LauncherParentResult::Back) | LauncherButton::InGameBack);
                let button_label = if back {
                    Some(tr("JIM:HqBack"))
                } else if button == LauncherButton::SetWindowSize {
                    Some(tr("JIM:SetWindowSize"))
                } else {
                    None
                };
                let selected = dialog.shell_button_selected(button) ||
                    (dialog.category() == Category::LauncherMain && button == LauncherButton::Category(Category::Display));
                paint.control(gui, node, layout.scale, button_label.as_deref().unwrap_or(label), selected, None);
            }
            Control::Setting(_) => paint.control(gui, node, layout.scale, label, false, None),
        }
    });
    paint.popup(gui);
}

pub(super) fn render(
    renderer: &RendererState,
    dialog: &OptionsDialogState,
    process_assets: &ProcessAssets,
    layout: &LauncherOptionsLayout,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let config = &renderer.gpu.config;
    let screen = RectPx::new(0, 0, config.width as i32, config.height as i32);
    let scale = layout.scale.factor();
    let pixels = (15.0 * scale).clamp(11.0, 24.0);
    let mut paint = Surface::new(renderer, None, pixels)
        .ok_or_else(|| anyhow::anyhow!("JIMAO advanced settings artwork is not available"))?;
    let bounds = RectPx::around(layout.controls.iter().map(|(_, rect)| *rect).chain([
        layout.title, layout.status_help,
    ])).unwrap_or(screen);
    paint.panel(bounds.outset((12.0 * scale).round() as i32).intersect(screen));
    paint.heading(&tr("JIM:HqSettings"), layout.title);
    paint.fill(RectPx::new(layout.title.x, layout.title.y + layout.title.h + 2, layout.title.w, 1), ACCENT, 0.55, 0.58);
    paint_options(&mut paint, dialog, layout);
    if let Some(help) = dialog.shell_status_help() {
        paint.help(&process_assets.csf_text(help), layout.status_help);
    }
    paint.draw(renderer, encoder, destination, Scene::Setup, "JIMAO advanced settings");
    Ok(())
}
