use crate::app::frontend::debrief::{self, ACCENT, Debrief, MUTED, TEXT};
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::frontend::state::FrontendState;
use crate::app::renderer_state::RendererState;
use crate::i18n::tr;
use crate::render::gpu::GpuContext;
use crate::ui::score_shell::{CONTINUE_BUTTON, NEXT_PAGE, PREVIOUS_PAGE, SCORE_DIALOG, ScorePage};
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::{menu_page, paging};

const CONTINUE_RECT: [i32; 4] = [690, 559, 200, 49];

pub(crate) fn nodes() -> jimao_gui::NodeSpec {
    use jimao_gui::{NodeKind, NodeSpec};
    NodeSpec::new(NodeKind::Dialog).children(
        [CONTINUE_BUTTON, PREVIOUS_PAGE, NEXT_PAGE]
            .map(|id| NodeSpec::new(NodeKind::Button).id(i32::from(id))),
    )
}

pub(crate) fn control_rect(gpu: &GpuContext, id: u16, paged: bool) -> Option<RectPx> {
    let [x, y, w, h] = match id {
        CONTINUE_BUTTON => CONTINUE_RECT,
        PREVIOUS_PAGE if paged => [70, 559, 136, 49],
        NEXT_PAGE if paged => [288, 559, 136, 49],
        _ => return None,
    };
    Some(debrief::rect(gpu, x, y, w, h))
}

pub(crate) fn controls(page: &ScorePage) -> [(u16, bool); 3] {
    let index = page.page_index();
    [
        (CONTINUE_BUTTON, true),
        (PREVIOUS_PAGE, index > 0),
        (NEXT_PAGE, index + 1 < page.page_count()),
    ]
}

pub(crate) fn score_title(page: &ScorePage) -> String {
    tr(if page.model.title_key == "GUI:SkirmishScore" {
        "JIM:DebriefSkirmish"
    } else {
        "JIM:DebriefMultiplayer"
    })
}

pub(crate) fn render_score_page(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> bool {
    let (Some(page), Some(art)) = (&frontend.score_page, &renderer.headquarters_art) else {
        return false;
    };
    let paged = page.page_count() > 1;
    let rect_of = |id| control_rect(&renderer.gpu, id, paged);
    let enabled = controls(page);
    let controller = &mut frontend.shell_controller;
    let _ = super::menu_page_render::page_tree(controller, SCORE_DIALOG, nodes, rect_of, &enabled);

    let mut view = Debrief::new(&renderer.gpu, art, &score_title(page));
    let texts = page.texts();
    view.text(
        &texts.game,
        view.at(70, 147, 385, 34),
        18.0,
        true,
        TextAlign::Left,
        MUTED,
    );
    view.text(
        &texts.time,
        view.at(484, 147, 406, 34),
        18.0,
        true,
        TextAlign::Right,
        MUTED,
    );

    let rows = &page.model.rows[page.visible_range()];
    let bottom = 234 + 36 * (rows.len() as i32).max(1);
    view.panel(view.at(70, 187, 820, bottom - 187), 0.82);
    let columns = [(99, 315), (425, 97), (532, 97), (639, 92), (743, 124)];
    for ((x, width), (index, title)) in columns.into_iter().zip(texts.headers.iter().enumerate()) {
        let align = if index == 0 {
            TextAlign::Left
        } else {
            TextAlign::Right
        };
        view.text(title, view.at(x, 193, width, 39), 17.0, true, align, ACCENT);
    }
    view.rule(view.at(70, 233, 820, 1), 0.58);
    for (index, row) in rows.iter().enumerate() {
        let y = 234 + index as i32 * 36;
        let team_color = row
            .rgb
            .map(|component| 0.22 + 0.78 * f32::from(component) / 255.0);
        view.marker(view.at(81, y + 14, 8, 8), team_color);
        for ((x, width), (column, value)) in
            columns.into_iter().zip(row.cells().into_iter().enumerate())
        {
            let align = if column == 0 {
                TextAlign::Left
            } else {
                TextAlign::Right
            };
            let color = if column == 4 { ACCENT } else { TEXT };
            view.text(
                &value,
                view.at(x, y, width, 36),
                19.0,
                column == 4,
                align,
                color,
            );
        }
        view.rule(view.at(70, y + 35, 820, 1), 0.18);
    }
    if rows.is_empty() {
        view.text(
            &tr("JIM:DebriefNoPlayers"),
            view.at(99, 234, 768, 36),
            18.0,
            false,
            TextAlign::Left,
            MUTED,
        );
    }
    if paged {
        view.text(
            &paging::counter_text(page.page_index(), page.page_count()),
            view.at(206, 559, 82, 49),
            18.0,
            false,
            TextAlign::Center,
            MUTED,
        );
    }

    let hovered = menu_page::hovered_id(controller, SCORE_DIALOG);
    let pressed = menu_page::pressed_id(controller, SCORE_DIALOG);
    let root = controller.root_in(SCORE_DIALOG);
    for (id, on) in enabled {
        let Some(bounds) = rect_of(id) else { continue };
        let key = match id {
            PREVIOUS_PAGE => "JIM:HqPrevious",
            NEXT_PAGE => "JIM:HqNext",
            _ => "JIM:HqContinue",
        };
        let focused = root
            .and_then(|root| controller.gui().find_id(root, i32::from(id)))
            .is_some_and(|node| controller.gui().focus() == Some(node));
        view.button(
            bounds,
            &tr(key),
            id == CONTINUE_BUTTON,
            pressed == Some(id),
            hovered == Some(id) || focused,
            on,
        );
    }
    view.encode(renderer, encoder, destination);
    true
}
