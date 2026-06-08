use jimao_gui::{NodeKind, NodeSpec};

use crate::app::frontend::debrief::{self, ACCENT, Debrief, MUTED, TEXT};
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::frontend::state::FrontendState;
use crate::app::renderer_state::RendererState;
use crate::i18n::tr;
use crate::render::gpu::GpuContext;
use crate::ui::campaign_score_shell::{
    CAMPAIGN_END_DIFFICULTY, CAMPAIGN_END_NAME, CAMPAIGN_END_NUMBER, CAMPAIGN_END_TIME,
    COMMENDATION_STATIC, CampaignScoreDialog, CampaignScorePage, ENEMIES_DESTROYED_VALUE_STATIC,
    PAR_TIME_VALUE_STATIC, RANK_STATIC, YOUR_TIME_VALUE_STATIC,
};
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::menu_page::{self, hovered_id, pressed_id};

const CONTINUE_BOUNDS: (i32, i32, i32, i32) = (695, 558, 195, 48);

pub(crate) fn continue_rect(gpu: &GpuContext) -> RectPx {
    let (x, y, w, h) = CONTINUE_BOUNDS;
    debrief::rect(gpu, x, y, w, h)
}

pub(crate) fn nodes(dialog: CampaignScoreDialog) -> NodeSpec {
    NodeSpec::new(NodeKind::Dialog).child(
        NodeSpec::new(NodeKind::Button)
            .id(i32::from(dialog.continue_button()))
            .label("JIM:CampaignDebriefContinue"),
    )
}

pub(crate) fn render_campaign_score_page(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> bool {
    let (Some(page), Some(art)) = (
        frontend.campaign_score_page.as_ref(),
        renderer.headquarters_art.as_ref(),
    ) else {
        return false;
    };
    let dialog = page.dialog;
    let title = tr(match dialog {
        CampaignScoreDialog::Victory => "JIM:CampaignDebriefTitle",
        CampaignScoreDialog::CampaignEnd => "JIM:CampaignDebriefFinalTitle",
    });
    let id = dialog.continue_button();
    let bounds = continue_rect(&renderer.gpu);
    let controller = &mut frontend.shell_controller;
    menu_page::sync_nodes(
        controller,
        dialog.id(),
        || nodes(dialog),
        |control| (control == id).then_some(bounds),
        &[],
    );
    let focused = controller
        .root_in(dialog.id())
        .and_then(|root| controller.gui().find_id(root, i32::from(id)))
        .is_some_and(|node| controller.gui().focus() == Some(node));
    let mut view = Debrief::new(&renderer.gpu, art, &title);
    match dialog {
        CampaignScoreDialog::Victory => mission(&mut view, page),
        CampaignScoreDialog::CampaignEnd => campaign(&mut view, page),
    }
    view.button(
        bounds,
        &tr("JIM:CampaignDebriefContinue"),
        true,
        pressed_id(controller, dialog.id()) == Some(id),
        focused || hovered_id(controller, dialog.id()) == Some(id),
        true,
    );
    view.encode(renderer, encoder, destination);
    true
}

fn mission(view: &mut Debrief<'_>, page: &CampaignScorePage) {
    view.panel(view.at(70, 160, 820, 164), 0.95);
    let stats = [
        ("JIM:CampaignDebriefMissionTime", YOUR_TIME_VALUE_STATIC),
        ("JIM:CampaignDebriefTargetTime", PAR_TIME_VALUE_STATIC),
        (
            "JIM:CampaignDebriefEnemiesDefeated",
            ENEMIES_DESTROYED_VALUE_STATIC,
        ),
    ];
    for (index, (label, id)) in stats.into_iter().enumerate() {
        let cell = 100 + index as i32 * 270;
        view.text(
            &tr(label),
            view.at(cell, 190, 245, 36),
            18.0,
            false,
            TextAlign::Left,
            MUTED,
        );
        view.text(
            value(page, id),
            view.at(cell, 226, 245, 66),
            46.0,
            true,
            TextAlign::Left,
            TEXT,
        );
    }
    let rank = value(page, RANK_STATIC);
    let commendation = value(page, COMMENDATION_STATIC);
    if !rank.is_empty() || !commendation.is_empty() {
        view.panel(view.at(70, 344, 820, 173), 0.9);
        view.rule(view.at(70, 344, 820, 2), 0.65);
        view.text(
            rank,
            view.at(100, 361, 758, 52),
            32.0,
            true,
            TextAlign::Left,
            ACCENT,
        );
        view.paragraph(commendation, view.at(100, 418, 758, 84), 22.0, TEXT);
    }
}

fn campaign(view: &mut Debrief<'_>, page: &CampaignScorePage) {
    view.panel(view.at(70, 146, 820, 75), 0.93);
    let fields = [
        (
            88,
            260,
            "JIM:CampaignDebriefCampaignName",
            CAMPAIGN_END_NAME,
        ),
        (
            357,
            150,
            "JIM:CampaignDebriefOperation",
            CAMPAIGN_END_NUMBER,
        ),
        (517, 160, "JIM:CampaignDifficulty", CAMPAIGN_END_DIFFICULTY),
        (
            691,
            180,
            "JIM:CampaignDebriefMissionTime",
            CAMPAIGN_END_TIME,
        ),
    ];
    for (x, w, label, id) in fields {
        view.text(
            &tr(label),
            view.at(x, 153, w, 24),
            14.0,
            false,
            TextAlign::Left,
            MUTED,
        );
        view.text(
            value(page, id),
            view.at(x, 178, w, 31),
            21.0,
            true,
            TextAlign::Left,
            TEXT,
        );
    }

    view.panel(view.at(70, 236, 820, 298), 0.93);
    let columns = [
        (88, 315, "JIM:CampaignDebriefPlayer", TextAlign::Left),
        (414, 104, "JIM:CampaignDebriefKills", TextAlign::Right),
        (528, 104, "JIM:CampaignDebriefLosses", TextAlign::Right),
        (642, 104, "JIM:CampaignDebriefBuilt", TextAlign::Right),
        (756, 115, "JIM:CampaignDebriefScore", TextAlign::Right),
    ];
    for (x, w, label, align) in columns {
        view.text(
            &tr(label),
            view.at(x, 241, w, 30),
            16.0,
            true,
            align,
            ACCENT,
        );
    }
    view.rule(view.at(88, 274, 783, 1), 0.55);
    for (row_index, row) in crate::ui::coop_score_shell::ROW_CELLS.iter().enumerate() {
        let Some(player) = page.cell(row[0]) else {
            break;
        };
        let y = 277 + row_index as i32 * 30;
        view.rule(view.at(88, y + 28, 783, 1), 0.19);
        for ((x, w, _, align), id) in columns.into_iter().zip(row) {
            let Some(cell) = page.cell(*id) else {
                continue;
            };
            let score = *id == row[4];
            let color = if score || cell.id == player.id {
                TEXT
            } else {
                MUTED
            };
            view.text(&cell.text, view.at(x, y, w, 28), 17.0, score, align, color);
        }
    }
}

fn value(page: &CampaignScorePage, id: u16) -> &str {
    page.statics.text(id).unwrap_or_default()
}
