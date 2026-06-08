use super::gui_paint::{ButtonArt, GuiStyle, SideButtons, paint_gui_styled};
use super::{chrome::*, *};
use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::movie_backdrop::{WidePage, beside_panel};
use crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas;
use crate::ui::main_menu_dialogs::options::OptionsDialogState;
use crate::ui::main_menu_dialogs::options::shell::{Control, LauncherOptionsLayout};
use crate::ui::shell::geom::{RectPx, ShellScale};
use crate::ui::skirmish_shell::SkirmishShellLayout;

pub(super) mod headquarters;
pub(super) mod surface;

#[derive(Clone, Copy)]
pub(crate) enum ColumnArt {
    Hidden,

    Panel,

    Side(SideButtons),
}

pub(crate) fn paint_page(
    ime: &ImeState,
    bit_font: &BitFont,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    dialog: &OptionsDialogState,
    scale: ShellScale,
    column: ColumnArt,
    covered: &[RectPx],
) -> HudPaint {
    let (gui, panel) = dialog.shell_gui();
    let art = |id| match dialog.shell_control(id)? {
        Control::Button(button) if button.on_page() => Some(ButtonArt::ModalSqueezed),
        Control::Button(_) => match column {
            ColumnArt::Hidden => None,
            ColumnArt::Panel => Some(ButtonArt::Panel),
            ColumnArt::Side(_) => Some(ButtonArt::Side),
        },
        _ => None,
    };
    let style = GuiStyle {
        art_of: Some(&art),
        side: match column {
            ColumnArt::Side(side) => Some(side),
            _ => None,
        },
        ..Default::default()
    };
    if frontend.skirmish_shell_chrome.is_some() {
        return paint_gui_styled(
            ime,
            bit_font,
            frontend,
            match_state,
            process_assets,
            gui,
            panel,
            scale,
            covered,
            style,
        );
    }

    let mut paint = HudPaint::default();
    if let ColumnArt::Side(_) = column {
        let side = gui
            .tree()
            .children(panel)
            .unwrap_or_default()
            .iter()
            .copied();
        for node in side.filter(|node| {
            gui.id_of(*node)
                .and_then(|id| art(id))
                .is_some_and(|art| art == ButtonArt::Side)
        }) {
            super::gui_paint::paint_gui_into(
                &mut paint,
                ime,
                bit_font,
                frontend,
                match_state,
                process_assets,
                None,
                gui,
                node,
                scale,
                covered,
                style,
            );
        }
    }
    paint
}

pub(crate) fn paint_options_settings(
    draw: &mut crate::render::shell_paint::ModalDraw,
    ime: &ImeState,
    bit_font: &BitFont,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    layout: &LauncherOptionsLayout,
    settings: &OptionsDialogState,
) {
    let list = settings.shell_popup_rect();
    let page = paint_page(
        ime,
        bit_font,
        frontend,
        match_state,
        process_assets,
        settings,
        layout.scale,
        ColumnArt::Hidden,
        list.as_slice(),
    );
    draw.sprites.extend(page.lane(Material::Controls).copied());
    draw.sprites.extend(page.lane(Material::Popup).copied());
    draw.text.extend(page.texts);
    draw.text.extend(page.popup_texts);
}

pub(super) fn launcher_background_instances(
    atlas: &SkirmishShellChromeAtlas,
    width: u32,
    height: u32,
    scale: ShellScale,
) -> Vec<SpriteInstance> {
    let common = crate::ui::skirmish_shell::compute_layout_on(scale, width, height);
    let mut out = Vec::new();
    if let Some(background) = super::modals::generic_shell_background_entry(atlas, &common) {
        if scale.is_unscaled() {
            push_entry_native(&mut out, background, 0, 0, SHELL_PARENT_BACKGROUND_DEPTH);
        } else {
            let dialog = scale.dialog_rect();
            push_entry_grown(
                &mut out,
                background,
                dialog.x,
                dialog.y,
                scale,
                SHELL_PARENT_BACKGROUND_DEPTH,
            );
        }
    }
    push_right_panel_base_instances(&mut out, atlas, &common, false);
    push_lower_strip_instance(&mut out, atlas, &common);
    out
}

pub(super) fn wide_panel_instances(
    atlas: &SkirmishShellChromeAtlas,
    common: &SkirmishShellLayout,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    push_right_panel_base_instances(&mut out, atlas, common, false);
    push_wide_lower_strip_instances(&mut out, atlas, common);
    out
}

pub(super) fn wide_background(
    page: WidePage,
    common: &SkirmishShellLayout,
) -> (WidePage, [RectPx; 2]) {
    let beside = beside_panel(common.right_panel.top.x, common.scale);
    (page, [beside, common.screen])
}

pub(crate) fn render_launcher_options(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &mut FrontendState,
    _match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let Some(dialog) = frontend.options_dialog.as_mut() else {
        return Ok(());
    };
    let layout = crate::app::frontend::shell_layout::launcher_options_layout(
        platform,
        renderer,
        &frontend.screen,
        &persistence.options_profile,
        dialog.category(),
    );
    dialog.shell_sync(&layout);
    headquarters::render(
        renderer,
        dialog,
        process_assets,
        &layout,
        encoder,
        destination,
    )?;
    frontend.status_screen_drawn = true;
    Ok(())
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use crate::ui::main_menu_dialogs::options::{Zoom, zoom_label};

    #[test]
    fn zoom_rows_name_the_battle_size() {
        let hd = (1920, 1080);
        let rows: Vec<_> = Zoom::choices(hd.0, hd.1)
            .into_iter()
            .map(|zoom| zoom_label(zoom, hd, false))
            .collect();
        assert_eq!(
            rows,
            [
                "Auto (1920x1080)",
                "100% (1920x1080)",
                "150% (1280x720)",
                "200% (960x540)"
            ]
        );

        assert_eq!(zoom_label(Zoom::Percent(150), hd, true), "150% (960x720)");
    }
}
