use super::*;
use crate::app::App;
use crate::ui::campaign_score_shell::{
    CampaignScoreDialog, CampaignScoreScreenModel,
};
use crate::ui::score_shell::{ScoreRow, ScoreScreenModel};
use crate::util::time::Instant;
use serde_json::{Value, json};

const SETTLE_FRAMES: u32 = 4;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScoreFixture {
    pub side: i32,
    pub rows: Option<usize>,
    pub hold_tick: Option<u32>,

    pub emblem_frame: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScoreTarget {

    Steady,

    HoverContinue,

    LeaveContinue,

}

const ART_POINT: (i32, i32) = (40, 300);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    MainMenu,

    Score,

    Hover,

    Left,

    Settling(u32),
}

pub(super) struct ScoreCapture {
    target: ScoreTarget,
    fixture: ScoreFixture,
    phase: Phase,
    route: Vec<Value>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum CampaignScorePhase {
    #[default]
    MainMenu,
    CampaignScore,
    Settling(u32),
}

fn synthetic_campaign_score_model() -> CampaignScoreScreenModel {
    CampaignScoreScreenModel {
        side: 0,
        par_time: "00:10:00".into(),
        your_time: "00:08:31".into(),
        enemies_destroyed: "17".into(),
        rank: "Captain".into(),
        commendation: "Mission completed ahead of schedule.".into(),
        ..Default::default()
    }
}

fn synthetic_campaign_end_model(side: i32) -> crate::ui::campaign_score_shell::CampaignEndModel {
    let row = |name: &str, rgb, score| ScoreRow {
        name: name.into(),
        rgb,
        kills: 17,
        losses: 4,
        built: 31,
        score,
    };
    crate::ui::campaign_score_shell::CampaignEndModel {
        side,
        campaign_name: "Synthetic campaign".into(),
        campaign_number: "Campaign 1".into(),
        difficulty: "Difficulty: Medium".into(),
        time: "Time: 01:08:31".into(),
        rows: vec![
            row("Player One", [255, 255, 0], 1200),
            row("Player Two", [0, 160, 255], 900),
        ],
    }
}

pub(super) struct CampaignScoreCapture {
    dialog: CampaignScoreDialog,
    fixture: ScoreFixture,
    phase: CampaignScorePhase,
    route: Vec<Value>,
}

impl CampaignScoreCapture {
    pub(super) fn new(campaign_end: bool, fixture: ScoreFixture) -> Self {
        Self {
            dialog: if campaign_end { CampaignScoreDialog::CampaignEnd } else { CampaignScoreDialog::Victory },
            fixture,
            phase: CampaignScorePhase::MainMenu,
            route: Vec::new(),
        }
    }

    pub(super) fn after_present(
        &mut self,
        state: &mut AppState,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        ensure!(self.fixture.hold_tick.is_none() && self.fixture.emblem_frame.is_none(),
            "The JIMAO campaign debrief does not have a legacy slide or emblem frame.");
        match self.phase {
            CampaignScorePhase::MainMenu if rendered == PresentedShell::Headquarters => {
                match self.dialog {
                    CampaignScoreDialog::CampaignEnd => App::open_campaign_end_page(
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        synthetic_campaign_end_model(self.fixture.side),
                    ),
                    CampaignScoreDialog::Victory => App::open_campaign_score_page(
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &mut state.audio,
                        CampaignScoreScreenModel {
                            side: self.fixture.side,
                            ..synthetic_campaign_score_model()
                        },
                        "Synthetic campaign debrief capture".into(),
                        String::new(),
                    ),
                }
                self.phase = CampaignScorePhase::CampaignScore;
                self.route.push(json!({
                    "dialog": self.dialog.id().0,
                    "frame": frame,
                    "action": "open JIMAO debrief through the production entry",
                }));
            }
            CampaignScorePhase::CampaignScore | CampaignScorePhase::Settling(_) => {
                ensure!(rendered == PresentedShell::Score && App::campaign_score_shell_active(&state.frontend),
                    "campaign capture left the JIMAO debrief");
                self.phase = match self.phase {
                    CampaignScorePhase::Settling(remaining) =>
                        CampaignScorePhase::Settling(remaining.saturating_sub(1)),
                    _ => CampaignScorePhase::Settling(SETTLE_FRAMES),
                };
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn ready(&self, frontend: &FrontendState) -> Result<bool> {
        if self.phase != CampaignScorePhase::Settling(0) {
            return Ok(false);
        }
        ensure!(App::campaign_score_shell_active(frontend) && frontend.shell_controller.top_id() == Some(self.dialog.id()),
            "campaign debrief lost its dialog");
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
    ) -> Value {
        json!({
            "schema_version": "jimao.campaign-debrief-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "dialog_resource_id": self.dialog.id().0,
            "fixture_kind": "synthetic UI review",
            "presenter_domain": "final-swapchain",
            "surface": {"width": request.width, "height": request.height,
                "format": format!("{format:?}"), "pixel_layout": "BGRA8",
                "row_order": "top-left", "row_stride": request.width * 4},
            "route": self.route,
            "capture_frame": frame,
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        })
    }
}

pub(super) fn click_campaign_continue(state: &mut AppState) -> Result<()> {
    let page = state.frontend.campaign_score_page.as_ref().context("campaign debrief is closed")?;
    let dialog = page.dialog;
    let button = crate::app::frontend::campaign_score_shell_render::continue_rect(&state.renderer.gpu);
    state.match_state.input.cursor_x = (button.x + button.w / 2) as f32;
    state.match_state.input.cursor_y = (button.y + button.h / 2) as f32;
    App::handle_campaign_score_mouse(state, None);
    App::handle_campaign_score_mouse(state, Some(true));
    ensure!(
        crate::ui::shell::menu_page::pressed_id(&state.frontend.shell_controller, dialog.id()) ==
            Some(dialog.continue_button()),
        "campaign Continue did not press the focused button"
    );
    App::handle_campaign_score_mouse(state, Some(false));
    ensure!(!App::campaign_score_shell_active(&state.frontend), "campaign Continue did not leave the debrief");
    Ok(())
}

fn comparison_model(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
) -> Result<ScoreScreenModel> {
    let rules = crate::app::state::active_rules(frontend, match_state)
        .context("score capture needs the rules")?;
    let color = |name: &str| -> Result<[u8; 3]> {
        let entry = crate::rules::color_scheme::scheme_entry_by_name(&rules.color_schemes, name)
            .with_context(|| format!("[Colors] has no {name}"))?;
        Ok(crate::rules::house_colors::house_text_rgb(
            &rules.color_schemes,
            crate::rules::house_colors::HouseColorIndex(entry as u8),
        ))
    };
    let computer = process_assets.csf_text("TXT_COMPUTER");
    Ok(ScoreScreenModel {
        title_key: "GUI:SkirmishScore",
        game_number: 1,
        elapsed_seconds: 79,
        side: 0,
        theme: None,
        rows: vec![
            ScoreRow {
                name: computer,
                rgb: color("DarkRed")?,
                kills: 0,
                losses: 0,
                built: 3,
                score: 0,
            },
            ScoreRow {
                name: "[New Player]".into(),
                rgb: color("DarkBlue")?,
                kills: 0,
                losses: 15,
                built: 0,
                score: 0,
            },
        ],
    })
}

impl ScoreCapture {
    pub(super) fn new(target: ScoreTarget, fixture: ScoreFixture) -> Self {
        Self {
            target,
            fixture,
            phase: Phase::MainMenu,
            route: Vec::new(),
        }
    }

    fn continue_point(state: &AppState) -> Result<(i32, i32)> {
        let rect = crate::app::frontend::score_shell_render::control_rect(
            &state.renderer.gpu,
            crate::ui::score_shell::CONTINUE_BUTTON,
            false,
        )
        .context("the JIMAO result has no Continue button")?;
        Ok((rect.x + rect.w / 2, rect.y + rect.h / 2))
    }

    fn set_pointer(input: &mut MatchInputState, point: (i32, i32)) {
        input.cursor_x = point.0 as f32;
        input.cursor_y = point.1 as f32;
    }

    pub(super) fn after_present(
        &mut self,
        state: &mut AppState,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.phase == Phase::MainMenu {
            if rendered == PresentedShell::Headquarters {
                let mut model =
                    comparison_model(&state.frontend, &state.match_state, &state.process_assets)?;
                model.side = self.fixture.side;
                if let Some(count) = self.fixture.rows {
                    let rows = model.rows.clone();
                    model.rows = rows.into_iter().cycle().take(count).collect();
                }
                App::open_score_page(
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    model,
                    String::new(),
                    String::new(),
                );
                self.route
                    .push(json!({"dialog": 0x108, "frame": frame, "action": "open"}));
                self.phase = Phase::Score;
            }
            return Ok(());
        }
        ensure!(
            App::score_shell_active(&state.frontend),
            "score capture left the score page"
        );
        if rendered != PresentedShell::Score {
            return Ok(());
        }
        match self.phase {
            Phase::Score if self.target == ScoreTarget::Steady => {
                if self.fixture.rows.is_some_and(|rows| rows > crate::ui::score_shell::SCORE_ROW_SLOTS) {
                    use crate::ui::score_shell::{NEXT_PAGE, PREVIOUS_PAGE};
                    for (button, expected) in [(NEXT_PAGE, 1), (PREVIOUS_PAGE, 0)] {
                        let bounds = crate::app::frontend::score_shell_render::control_rect(
                            &state.renderer.gpu, button, true,
                        ).context("JIMAO score page control missing")?;
                        Self::set_pointer(&mut state.match_state.input, (bounds.x + bounds.w / 2, bounds.y + bounds.h / 2));
                        for down in [None, Some(true), Some(false)] {
                            App::handle_score_shell_mouse(state, down);
                        }
                        ensure!(state.frontend.score_page.as_ref().is_some_and(|page| page.page_index() == expected),
                            "score pagination did not land on page {}", expected + 1);
                        self.route.push(json!({"dialog": 0x108, "frame": frame, "action": "change scoreboard page", "page": expected + 1}));
                    }
                    Self::set_pointer(&mut state.match_state.input, ART_POINT);
                    App::handle_score_shell_mouse(state, None);
                }
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            Phase::Score => {
                let point = Self::continue_point(state)?;
                Self::set_pointer(&mut state.match_state.input, point);
                App::handle_score_shell_mouse(state, None);
                self.route.push(json!({"dialog": 0x108, "frame": frame, "action": "hover Continue"}));
                self.phase = Phase::Hover;
            }
            Phase::Hover if self.target == ScoreTarget::LeaveContinue => {
                Self::set_pointer(&mut state.match_state.input, ART_POINT);
                App::handle_score_shell_mouse(state, None);
                self.route.push(json!({"dialog": 0x108, "frame": frame,
                    "action": "move onto the art", "point": [ART_POINT.0, ART_POINT.1]}));
                self.phase = Phase::Left;
            }
            Phase::Hover | Phase::Left => self.phase = Phase::Settling(SETTLE_FRAMES),
            Phase::Settling(remaining) if remaining > 0 => {
                self.phase = Phase::Settling(remaining - 1);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn ready(&self, frontend: &FrontendState) -> Result<bool> {
        if self.phase != Phase::Settling(0) {
            return Ok(false);
        }
        ensure!(
            App::score_shell_active(frontend),
            "score capture left the score page"
        );
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
    ) -> Value {
        json!({
            "schema_version": "jimao.score-shell-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "target": format!("{:?}", self.target),
            "parity_certification": "NONE", "presenter_domain": "jimao-debrief-swapchain",
            "surface": {"width": request.width, "height": request.height, "format": format!("{format:?}"),
                "pixel_layout": "BGRA8", "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y, "policy": "software-composited"},
            "route": self.route, "capture_frame": frame,
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        })
    }
}
