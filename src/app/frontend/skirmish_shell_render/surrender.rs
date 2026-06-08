use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::app::input::surrender::{self, SurrenderButton};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::render::batch::BatchTexture;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::geom::RectPx;

pub(crate) struct SurrenderDraw<'a> {
    layers: Vec<(&'a BatchTexture, wgpu::Buffer, u32)>,
}

pub(crate) fn surrender_draw<'a>(
    renderer: &RendererState,
    art: &'a HeadquartersArt,
    screen: &GameScreen,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
) -> Option<SurrenderDraw<'a>> {
    let presentation = &match_state.match_presentation;
    if presentation.in_game_menu != InGameMenuState::Surrender {
        return None;
    }

    let layout = surrender::layout(renderer, screen);
    let root = surrender::root(presentation)?;
    let gui = presentation.dialog_ui.gui();
    let [ink, white, muted, accent] = [
        [0.028, 0.060, 0.051],
        [0.92, 0.96, 0.94],
        [0.74, 0.82, 0.78],
        [0.53, 0.86, 0.75],
    ];
    let body = crate::i18n::tr("JIM:HqSurrenderBody");
    let dialog = layout.dialog;
    let title = crate::i18n::tr("JIM:HqSurrenderTitle");
    let title_rect = RectPx::new(dialog.x + 22, dialog.y + 15, dialog.w - 44, 36);
    let body_style = TextStyle {
        pixels: 16.0,
        bold: false,
        align: TextAlign::Left,
        color: muted,
        depth: 0.016,
    };
    let mut labels = art.font.line(
        &title,
        title_rect,
        TextStyle {
            pixels: 24.0,
            bold: true,
            color: white,
            ..body_style
        },
    );
    labels.extend(art.font.paragraph(&body, layout.body, body_style));

    let mut buttons = Vec::new();
    for (button, key, fallback, tone) in [
        (SurrenderButton::Ok, "TXT_OK", "OK", ButtonTone::Secondary),
        (
            SurrenderButton::Cancel,
            "JIM:Cancel",
            "Cancel",
            ButtonTone::Primary,
        ),
    ] {
        let id = button as u16;
        let bounds = layout.rect_of(id)?;
        let node = gui.find_id(root, i32::from(id));
        let hot = node.is_some() && (gui.hovered() == node || gui.focused_control() == node);
        let tint = if surrender::pressed(presentation, button) {
            [0.77, 0.90, 0.84]
        } else if hot {
            [1.18, 1.28, 1.21]
        } else {
            [1.0; 3]
        };
        buttons.push((bounds, tone, tint, 1.0));
        labels.extend(art.font.line(
            &process_assets.csf_label(key, fallback),
            bounds.outset(-4),
            TextStyle {
                bold: true,
                align: TextAlign::Center,
                color: if button == SurrenderButton::Cancel {
                    ink
                } else {
                    white
                },
                ..body_style
            },
        ));
    }

    let (width, height) = renderer.render_size(screen);
    let frame = RectPx::new(0, 0, width as i32, height as i32);
    let divider = RectPx::new(
        dialog.x + 22,
        title_rect.y + title_rect.h + 5,
        dialog.w - 44,
        1,
    );
    let layers = [
        TexturedDraw {
            texture: &art.fill,
            instances: vec![
                quad(frame, 0.070, [0.0; 3], 0.64),
                quad(dialog.outset(1), 0.062, accent, 0.58),
                quad(dialog, 0.061, ink, 1.0),
            ],
        },
        art.panel(dialog, 0.56, 0.057),
        TexturedDraw {
            texture: &art.fill,
            instances: vec![quad(divider, 0.050, accent, 0.65)],
        },
        art.buttons(buttons, 0.035),
        TexturedDraw {
            texture: art.font.atlas(),
            instances: labels,
        },
    ];

    let camera = [match_state.input.camera_x, match_state.input.camera_y];
    let layers = layers
        .into_iter()
        .filter_map(|mut layer| {
            for sprite in &mut layer.instances {
                sprite.position[0] += camera[0];
                sprite.position[1] += camera[1];
            }
            let (buffer, count) = renderer
                .batch_renderer
                .create_instance_buffer(&renderer.gpu, &layer.instances)?;
            Some((layer.texture, buffer, count))
        })
        .collect();
    Some(SurrenderDraw { layers })
}

impl SurrenderDraw<'_> {
    pub(crate) fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, renderer: &'a RendererState) {
        for (texture, buffer, count) in &self.layers {
            renderer
                .batch_renderer
                .draw_with_buffer_ui_passthrough(pass, texture, buffer, *count);
        }
    }
}
