use crate::util::time::{Duration, Instant};

use super::descriptor::DialogResourceId;
use super::geom::RightPanelRects;

pub(crate) const WAVE_TICK_MS: u32 = 30;

pub(crate) const WAVE_TAIL_TICKS: u32 = 6;

pub(crate) const WAVE_RAMP_STEPS: i32 = 6;

struct WaveFrames {
    before: i32,
    base: i32,
    after: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaveDirection {
    SlideIn,

    SlideOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlideDialogSpec {
    pub dialog_id: u16,
    pub top_buttons: u32,
    pub bottom_button: bool,

    pub map_button: bool,

    pub top_panel: bool,

    pub campaign_score: bool,
}

impl SlideDialogSpec {

    const fn new(dialog_id: u16, top_buttons: u32) -> Self {
        Self {
            dialog_id,
            top_buttons,
            bottom_button: true,
            map_button: false,
            top_panel: false,
            campaign_score: false,
        }
    }

    const fn map_button(self) -> Self {
        Self {
            map_button: true,
            ..self
        }
    }

    const fn top_panel(self) -> Self {
        Self {
            top_panel: true,
            ..self
        }
    }

    const fn campaign_score(self) -> Self {
        Self {
            campaign_score: true,
            ..self
        }
    }

    pub(crate) fn column(self, rows: u32) -> SlideColumn {
        SlideColumn {
            rows,
            top_buttons: self.top_buttons,
            bottom_button: self.bottom_button,
            button_above_back: false,
            map_button: self.map_button,
            top_panel: self.top_panel,
            campaign_score: self.campaign_score,
        }
    }
}

pub(crate) const RENDERED_SHELL_SLIDES: &[SlideDialogSpec] = &[
    SlideDialogSpec::new(0x00BB, 2),
    SlideDialogSpec::new(0x00BC, 2).map_button().top_panel(),
    SlideDialogSpec::new(0x00BD, 1).map_button().top_panel(),
    SlideDialogSpec::new(0x00C2, 3).map_button().top_panel(),
    SlideDialogSpec::new(0x00C9, 2).map_button().top_panel(),
    SlideDialogSpec::new(0x00E2, 5),
    SlideDialogSpec::new(0x0101, 3),
    SlideDialogSpec::new(0x0129, 1),
    SlideDialogSpec::new(0x0102, 2).map_button().top_panel(),
    SlideDialogSpec::new(0x0094, 0),
    SlideDialogSpec::new(0x00B7, 1),
    SlideDialogSpec::new(0x00D5, 2),
    SlideDialogSpec::new(0x010E, 6),
    SlideDialogSpec::new(0x010F, 3),
    SlideDialogSpec::new(0x0113, 8).top_panel(),
    SlideDialogSpec::new(
        crate::ui::mods_shell::DIALOG.0,
        crate::ui::mods_shell::PAGE.stacked.len() as u32,
    ),
    SlideDialogSpec::new(0x02BC, 2),
    SlideDialogSpec::new(0x0112, 1),
    SlideDialogSpec::new(0x0117, 0),
    SlideDialogSpec::new(0x0122, 1),
    SlideDialogSpec::new(0x0116, 5),
    SlideDialogSpec::new(0x0114, 5),
    SlideDialogSpec::new(0x00FE, 1),
    SlideDialogSpec::new(0x00D6, 0),
    SlideDialogSpec::new(0x00A3, 0),
    SlideDialogSpec::new(0x006B, 2).top_panel(),
    SlideDialogSpec::new(0x0108, 0),
    SlideDialogSpec::new(0x0103, 0).campaign_score(),
    SlideDialogSpec::new(0x0BC7, 0).campaign_score(),
    SlideDialogSpec::new(0x0105, 4).top_panel(),
];

pub(crate) fn slide_spec_for(id: DialogResourceId) -> Option<SlideDialogSpec> {
    RENDERED_SHELL_SLIDES
        .iter()
        .find(|spec| spec.dialog_id == id.0)
        .copied()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlideColumn {

    pub button_above_back: bool,

    pub rows: u32,
    pub top_buttons: u32,
    pub bottom_button: bool,
    pub map_button: bool,
    pub top_panel: bool,

    pub campaign_score: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ColumnDraw {
    pub row: u32,
    pub frame: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelArt {

    Sdtp(usize),

    Warning(usize),

    MapButton(usize),

    Scrt(usize),

    ScrBackdrop,
}

pub(crate) fn panel_art_origin(
    panel: RightPanelRects,
    art: PanelArt,
    shape_w: i32,
    shape_h: i32,
) -> (i32, i32) {
    match art {
        PanelArt::Sdtp(_) | PanelArt::Warning(_) => (panel.top.x, panel.top.y),
        PanelArt::MapButton(_) => (
            panel.tile.x + panel.tile.w - shape_w,
            panel.tile.y + panel.tile.h - shape_h,
        ),

        PanelArt::Scrt(_) | PanelArt::ScrBackdrop => (0, 0),
    }
}

impl SlideColumn {

    pub(crate) fn total_ticks(self) -> u32 {
        self.rows + 3 + WAVE_TAIL_TICKS
    }

    fn entry_tick(self, c: u32) -> i32 {
        let rows = self.rows;
        match c {
            c if c < rows => c as i32 + 1,
            c if c == rows + 1 => rows as i32 + 3,
            _ => 0,
        }
    }

    pub(crate) fn button_draws(self, tick: u32, direction: WaveDirection) -> Vec<ColumnDraw> {
        let tick = tick as i32;
        let first = u32::from(self.map_button);

        let regular = self
            .rows
            .saturating_sub(u32::from(self.bottom_button))
            .max(self.top_buttons);
        let mut draws: Vec<ColumnDraw> = (0..regular)
            .map(|c| ColumnDraw {
                row: first + c,
                frame: frame_for_tick(
                    tick,
                    self.entry_tick(c),
                    c < self.top_buttons
                        || (self.button_above_back && first + c == self.rows.saturating_sub(2)),
                    direction,
                ),
            })
            .collect();
        if self.bottom_button {
            draws.push(ColumnDraw {
                row: self.rows - 1,
                frame: frame_for_tick(tick, self.rows as i32, true, direction),
            });
        }
        draws
    }

    pub(crate) fn panel_art(self, tick: u32, direction: WaveDirection) -> Vec<PanelArt> {
        let entering = direction == WaveDirection::SlideIn;
        let tick = tick as i32;

        if self.campaign_score {
            return if entering {
                vec![PanelArt::Scrt(
                    (WAVE_RAMP_STEPS - 1 - tick.min(WAVE_RAMP_STEPS - 1)) as usize,
                )]
            } else if tick < WAVE_RAMP_STEPS {
                vec![PanelArt::Scrt(tick as usize)]
            } else {
                vec![PanelArt::ScrBackdrop]
            };
        }
        let map = self.map_button.then(|| {
            let frame = match (entering, tick < WAVE_RAMP_STEPS) {
                (true, true) => 6 - tick,
                (true, false) => 0,
                (false, true) => 1 + tick,
                (false, false) => 6,
            };
            PanelArt::MapButton(frame as usize)
        });
        let map_under = !entering && tick >= WAVE_RAMP_STEPS;
        let mut art = Vec::new();
        if map_under {
            art.extend(map);
        }
        if self.top_panel {
            let delta = tick - (self.rows as i32 + 3);
            if delta < 0 {
                art.push(PanelArt::Sdtp(usize::from(!entering)));
            } else {
                art.push(PanelArt::Sdtp(1));
                let frame = if entering { 5 - delta } else { delta };
                art.push(PanelArt::Warning(frame.clamp(0, 5) as usize));
            }
        }
        if !map_under {
            art.extend(map);
        }
        art
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ShellFrameWave {
    last_step_at: Instant,
    tick: u32,
    column: SlideColumn,
    direction: WaveDirection,
}

impl ShellFrameWave {
    pub(crate) fn new(column: SlideColumn, direction: WaveDirection, now: Instant) -> Self {
        Self {
            last_step_at: now,
            tick: 0,
            column,
            direction,
        }
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.tick >= self.column.total_ticks()
    }

    pub(crate) fn tick(&self) -> u32 {
        self.tick
    }

    pub(crate) fn hold_for_capture(&mut self) {
        self.last_step_at = Instant::now() + Duration::from_secs(3600);
    }

    pub(crate) fn advance(&mut self, now: Instant) {
        let step = Duration::from_millis(u64::from(WAVE_TICK_MS));
        if !self.is_complete() && now.duration_since(self.last_step_at) >= step {
            self.tick += 1;
            self.last_step_at += step;
        }
    }

    pub(crate) fn button_draws(&self) -> Vec<ColumnDraw> {
        self.column.button_draws(self.tick, self.direction)
    }

    pub(crate) fn panel_art(&self) -> Vec<PanelArt> {
        self.column.panel_art(self.tick, self.direction)
    }
}

fn frame_for_tick(tick: i32, entry_tick: i32, button: bool, direction: WaveDirection) -> usize {
    let f = match (button, direction) {
        (true, WaveDirection::SlideIn) => WaveFrames {
            before: 10,
            base: 10,
            after: 1,
        },
        (true, WaveDirection::SlideOut) => WaveFrames {
            before: 1,
            base: 5,
            after: 10,
        },
        (false, WaveDirection::SlideIn) => WaveFrames {
            before: 10,
            base: 16,
            after: 0,
        },
        (false, WaveDirection::SlideOut) => WaveFrames {
            before: 0,
            base: 11,
            after: 10,
        },
    };
    let dir = match direction {
        WaveDirection::SlideIn => -1,
        WaveDirection::SlideOut => 1,
    };
    let delta = tick - entry_tick;
    let frame = if delta < 0 {
        f.before
    } else if delta < WAVE_RAMP_STEPS {
        f.base + delta * dir
    } else {
        f.after
    };
    frame.max(0) as usize
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::geom;

    const SDBTNANM_SIZE: (i32, i32) = (156, 42);
    const SDTP_SIZE: (i32, i32) = (168, 199);
    const SDWRNTMP_SIZE: (i32, i32) = (168, 177);
    const SDMPBTN_SIZE: (i32, i32) = (156, 84);

    fn spec(dialog_id: u16) -> SlideDialogSpec {
        slide_spec_for(DialogResourceId(dialog_id)).expect("rendered dialog")
    }

    fn button_draw_at(screen: (i32, i32), draw: ColumnDraw) -> [i64; 3] {
        let panel = geom::right_panel_rects(screen.0, screen.1);
        let cell = panel.row_cell(draw.row as i32, SDBTNANM_SIZE.0, SDBTNANM_SIZE.1);
        [i64::from(cell.x), i64::from(cell.y), draw.frame as i64]
    }

    fn art_at(screen: (i32, i32), art: PanelArt) -> (String, i64, i64, i64) {
        let panel = geom::right_panel_rects(screen.0, screen.1);
        let (name, frame, (x, y)) = match art {
            PanelArt::Sdtp(frame) => {
                let origin = panel_art_origin(panel, art, SDTP_SIZE.0, SDTP_SIZE.1);
                ("SDTP", frame, origin)
            }
            PanelArt::Warning(frame) => {
                let origin = panel_art_origin(panel, art, SDWRNTMP_SIZE.0, SDWRNTMP_SIZE.1);
                ("SDWRNTMP", frame, origin)
            }
            PanelArt::MapButton(frame) => {
                let origin = panel_art_origin(panel, art, SDMPBTN_SIZE.0, SDMPBTN_SIZE.1);
                ("SDMPBTN", frame, origin)
            }

            PanelArt::Scrt(frame) => {
                let (ox, oy) = geom::dialog_origin(screen.0, screen.1);
                let x = ox + if screen.0 >= 800 { 80 } else { 0 };
                ("xSCRT", frame, (x, oy))
            }
            PanelArt::ScrBackdrop => {
                let (ox, oy) = geom::dialog_origin(screen.0, screen.1);
                ("xSCRBK", 0, (ox, oy))
            }
        };
        (name.into(), frame as i64, i64::from(x), i64::from(y))
    }

    #[test]
    fn a_wave_draws_the_column_of_its_current_tick() {
        let t0 = Instant::now();
        let column = spec(0x0129).column(9);
        let mut wave = ShellFrameWave::new(column, WaveDirection::SlideOut, t0);
        assert_eq!(
            wave.button_draws(),
            column.button_draws(0, WaveDirection::SlideOut)
        );
        for tick in 1..=4u64 {
            wave.advance(t0 + Duration::from_millis(30 * tick));
        }
        assert_eq!(wave.tick(), 4);
        assert_eq!(
            wave.button_draws(),
            column.button_draws(4, WaveDirection::SlideOut)
        );
        assert!(
            wave.panel_art().is_empty(),
            "0x129 has no top panel or map button"
        );
        for tick in 5..=column.total_ticks() as u64 {
            wave.advance(t0 + Duration::from_millis(30 * tick));
        }
        assert!(wave.is_complete());
    }

    #[test]
    fn advance_steps_one_frame_per_30ms_and_never_collapses() {
        let t0 = Instant::now();
        let mut w = ShellFrameWave::new(spec(0x0101).column(9), WaveDirection::SlideIn, t0);
        w.advance(t0 + Duration::from_millis(29));
        assert_eq!(w.tick(), 0);
        w.advance(t0 + Duration::from_millis(30));
        assert_eq!(w.tick(), 1);

        w.advance(t0 + Duration::from_millis(1030));
        assert_eq!(w.tick(), 2);
    }

    #[test]
    fn modal_and_in_game_dialogs_do_not_slide() {

        for id in [0x0120u16, 0x00CE, 0x0BBB] {
            assert_eq!(
                slide_spec_for(DialogResourceId(id)),
                None,
                "{id:#06x} must not slide"
            );
        }
    }
}
