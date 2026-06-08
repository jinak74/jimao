use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::frontend::state::FrontendState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::ui::movies_credits_shell::{
    MOVIE_LIST_DIALOG, MOVIE_LIST_PAGE, MOVIES_CREDITS_PAGE, MovieListLayout, PLAY_MOVIE_CONTROL,
};
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::menu_page;
use crate::ui::shell::menu_page::MenuPageLayout;

const WHITE: [f32; 3] = [0.92, 0.96, 0.94];
const MUTED: [f32; 3] = [0.66, 0.76, 0.71];
const INK: [f32; 3] = [0.04, 0.11, 0.09];
const ACCENT: [f32; 3] = [0.53, 0.88, 0.76];
const PANEL: [f32; 3] = [0.044, 0.068, 0.061];

pub(super) enum ArchivePage<'a> {
    Menu(&'a MenuPageLayout),
    List(&'a MovieListLayout),
}

pub(super) fn render(
    art: &HeadquartersArt,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    page: ArchivePage<'_>,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let gpu = &renderer.gpu;
    let w = gpu.config.width as i32;
    let h = gpu.config.height as i32;
    let window = RectPx::new(0, 0, w, h);
    let scale = (h as f32 / 720.0).clamp(0.72, 2.5);
    let px = |size: f32| (size * scale).round() as i32;
    let controller = &frontend.shell_controller;
    let gui = controller.gui();
    let mut surfaces = Vec::new();
    let mut buttons = Vec::new();
    let mut labels = Vec::new();
    let mut line = |text: &str, rect, size, bold, align, color| {
        labels.extend(art.font.line(
            text,
            rect,
            TextStyle {
                pixels: size * scale,
                bold,
                align,
                color,
                depth: 0.12,
            },
        ));
    };

    let (layout, spec, actions) = match page {
        ArchivePage::Menu(layout) => {
            let left = layout.right_panel.top.x;
            let title = RectPx::new(px(50.0), px(58.0), (left - px(100.0)).max(1), px(57.0));
            line(
                &crate::i18n::tr("JIM:HqMedia"),
                title,
                34.0,
                true,
                TextAlign::Left,
                WHITE,
            );
            surfaces.push(quad(
                RectPx::new(title.x, title.y + title.h, px(56.0), 2),
                0.49,
                ACCENT,
                0.92,
            ));
            (
                layout,
                &MOVIES_CREDITS_PAGE,
                &[
                    (0x068D, "JIM:HqMediaSneakPeeks", false),
                    (0x068E, "JIM:HqMediaBrowse", true),
                    (0x068F, "JIM:HqMediaCredits", false),
                    (0x0686, "JIM:HqBack", false),
                ][..],
            )
        }
        ArchivePage::List(layout) => {
            line(
                &crate::i18n::tr("JIM:HqMediaSelect"),
                layout.prompt,
                26.0,
                true,
                TextAlign::Left,
                WHITE,
            );
            if let (Some(list), Some((geometry, view))) = (
                frontend.movie_list.as_ref(),
                super::family_list_view(controller, MOVIE_LIST_DIALOG),
            ) {
                surfaces.push(quad(geometry.outer.outset(1), 0.67, ACCENT, 0.43));
                surfaces.push(quad(geometry.outer, 0.64, PANEL, 0.94));
                for (row, movie) in list
                    .iter()
                    .enumerate()
                    .skip(view.top)
                    .take(geometry.visible_rows)
                {
                    let bounds = geometry.row(row - view.top);
                    let selected = view.selected == Some(row);
                    if selected {
                        surfaces.push(quad(bounds, 0.48, ACCENT, 0.22));
                        surfaces.push(quad(
                            RectPx::new(bounds.x, bounds.y, 2, bounds.h),
                            0.46,
                            ACCENT,
                            1.0,
                        ));
                    }
                    let text = process_assets.csf_text(movie.label_key);
                    let inset = px(9.0).min(bounds.w / 3);
                    let label =
                        RectPx::new(bounds.x + inset, bounds.y, bounds.w - 2 * inset, bounds.h);
                    line(&text, label, 15.0, selected, TextAlign::Left, WHITE);
                }
                if let Some(bar) = geometry.scrollbar {
                    surfaces.push(quad(bar, 0.48, ACCENT, 0.16));
                    let arrows = geometry.metrics.arrow_h.min(bar.h / 2);
                    for (title, y) in [("↑", bar.y), ("↓", bar.y + bar.h - arrows)] {
                        let bounds = RectPx::new(bar.x, y, bar.w, arrows);
                        buttons.push((bounds, ButtonTone::Secondary, [1.0; 3], 1.0));
                        line(title, bounds, 13.0, true, TextAlign::Center, WHITE);
                    }
                    if let Some(thumb) = geometry.thumb {
                        surfaces.push(quad(thumb, 0.38, ACCENT, 0.71));
                    }
                }
            }
            (
                &layout.page,
                &MOVIE_LIST_PAGE,
                &[
                    (PLAY_MOVIE_CONTROL, "JIM:HqMediaPlay", true),
                    (0x0686, "JIM:HqBack", false),
                ][..],
            )
        }
    };

    let divider = layout.right_panel.top.x.clamp(0, w);
    surfaces.push(quad(
        RectPx::new(divider, 0, w - divider, h),
        0.84,
        PANEL,
        0.82,
    ));
    surfaces.push(quad(RectPx::new(divider, 0, 1, h), 0.71, ACCENT, 0.39));
    let root = controller.root_in(spec.dialog);
    let captured = root.and_then(|root| crate::ui::shell::page::captured_in(gui, root));
    let hovered = menu_page::hovered_id(controller, spec.dialog);
    let selected_movie =
        crate::ui::movies_credits_shell::family_list_selected(controller, spec.dialog);
    for &(id, key, primary) in actions {
        let Some(rect) = layout.button_rect(id) else {
            continue;
        };
        let node = root.and_then(|root| gui.find_id(root, id.into()));
        let focused = node.is_some() && node == gui.focused_control();
        let pressed = node.is_some() && node == captured;
        let enabled = id != PLAY_MOVIE_CONTROL || selected_movie.is_some();
        let tint = if !enabled {
            [0.72, 0.77, 0.74]
        } else if pressed {
            [0.78, 0.87, 0.83]
        } else if focused || hovered == Some(id) {
            [1.17, 1.24, 1.21]
        } else {
            [1.0; 3]
        };
        let tone = if enabled && primary {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        };
        buttons.push((rect, tone, tint, if enabled { 1.0 } else { 0.56 }));
        let inset = px(8.0).min(rect.w / 4);
        let bounds = RectPx::new(rect.x + inset, rect.y, rect.w - 2 * inset, rect.h);
        let color = if !enabled {
            MUTED
        } else if primary {
            INK
        } else {
            WHITE
        };
        line(
            &crate::i18n::tr(key),
            bounds,
            17.0,
            true,
            TextAlign::Center,
            color,
        );
    }

    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let draws = [
        art.backdrop(Scene::Briefing, window, 1.0, 0.99),
        TexturedDraw {
            texture: &art.fill,
            instances: surfaces,
        },
        art.buttons(buttons, 0.31),
        TexturedDraw {
            texture: art.font.atlas(),
            instances: labels,
        },
    ];
    encode_sprite_pass(
        gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, &renderer.depth_view),
        "Headquarters movie archive",
        &draws,
    );
    frontend.status_screen_drawn = true;
}
