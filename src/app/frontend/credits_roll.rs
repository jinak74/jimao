use std::collections::VecDeque;

use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::shell_paint::TEXT_DEPTH;
use crate::render::shell_text::ScissorRect;
use crate::ui::movies_credits_shell::{CreditLine, CreditsLayoutFlags};

pub(crate) const CREDITS_BOX_WIDTH: i32 = 0x208;

pub(crate) const CREDITS_FADE_ROWS: u32 = 32;

pub(crate) const CREDITS_TEXT_RGB: [f32; 3] = [1.0, 1.0, 128.0 / 255.0];

const FRAME_BUCKETS: u64 = 2;

const SCROLL_STEP: i32 = 2;

const DELETE_BELOW: i32 = -0x15;

#[derive(Clone, Copy)]
pub(crate) struct CreditsViewport {
    scale: f32,
    pub(crate) surface_height: i32,
    pub(crate) scissor: ScissorRect,
    pub(crate) fade_rows: u32,
}

impl CreditsViewport {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let scale = super::shell_layout::shell_scale_for_screen((width, height)).factor();
        let box_width = (CREDITS_BOX_WIDTH as f32 * scale).round() as u32;
        let x = width.saturating_sub(box_width) / 2;
        Self {
            scale,
            surface_height: (height as f32 / scale).round() as i32,
            scissor: ScissorRect {
                x,
                y: 0,
                w: box_width.min(width.saturating_sub(x)),
                h: height,
            },
            fade_rows: (CREDITS_FADE_ROWS as f32 * scale).round() as u32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreditsInput {

    Escape,

    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Scrolling,

    Hold {
        waiting: bool,
    },
    Done,
}

#[derive(Debug, Clone)]
struct RollLine {
    text: String,
    y: i32,
    flags: CreditsLayoutFlags,
    width: i32,
}

#[derive(Debug, Clone)]
pub(crate) struct CreditsRoll {
    lines: Vec<RollLine>,
    phase: Phase,

    frame: u64,
    start_bucket: u64,

    counter_c: i32,
    counter_k: i32,
    pending: VecDeque<CreditsInput>,

    capture_hold: bool,
}

impl CreditsRoll {

    pub(crate) fn new(lines: Vec<CreditLine>, font: &BitFont, now_bucket: u64) -> Self {
        let lines = lines
            .into_iter()
            .map(|line| RollLine {
                width: font.text_width(&line.text) as i32,
                text: line.text,
                y: line.y,
                flags: line.flags,
            })
            .collect::<Vec<_>>();
        let mut roll = Self {
            phase: if lines.is_empty() {
                Phase::Hold { waiting: false }
            } else {
                Phase::Scrolling
            },
            lines,
            frame: 0,
            start_bucket: now_bucket,
            counter_c: 0,
            counter_k: 0,
            pending: VecDeque::new(),
            capture_hold: false,
        };
        if roll.phase == Phase::Scrolling {
            roll.produce_frame();
        }
        roll
    }

    pub(crate) fn push_input(&mut self, input: CreditsInput) {
        if self.phase != Phase::Done {
            self.pending.push_back(input);
        }
    }

    pub(crate) fn finished(&self) -> bool {
        self.phase == Phase::Done
    }

    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    pub(crate) fn hold_at_frame_for_capture(&mut self, target: u64) {
        while self.phase == Phase::Scrolling && self.frame < target && !self.lines.is_empty() {
            self.produce_frame();
        }
        self.capture_hold = true;
    }

    fn frame_due(&self, now_bucket: u64) -> bool {
        now_bucket.saturating_sub(self.start_bucket) >= FRAME_BUCKETS * self.frame
    }

    fn produce_frame(&mut self) {
        self.frame += 1;
        self.counter_c += 1;
        if self.counter_c > 200 && self.counter_k < 16 {
            self.counter_k += 1;
            self.counter_c = 0;
        }
        for index in (0..self.lines.len()).rev() {
            self.lines[index].y -= SCROLL_STEP;
            if self.lines[index].y <= DELETE_BELOW {
                self.lines.remove(index);
                break;
            }
        }
    }

    pub(crate) fn advance(&mut self, now_bucket: u64) -> bool {
        if self.capture_hold {
            return false;
        }
        let mut changed = false;
        loop {
            match self.phase {
                Phase::Done => return changed,
                Phase::Scrolling => {

                    let input = self.pending.front().copied();
                    if input.is_none() && !self.frame_due(now_bucket) {
                        return changed;
                    }
                    if let Some(input) = input {
                        self.pending.pop_front();
                        if input == CreditsInput::Escape {
                            self.enter_hold();
                            continue;
                        }
                    }
                    if self.lines.is_empty() {
                        self.enter_hold();
                        continue;
                    }
                    self.produce_frame();
                    changed = true;
                }
                Phase::Hold { waiting } => {

                    if !self.pending.is_empty() {
                        self.phase = Phase::Done;
                        continue;
                    }
                    if waiting && !self.frame_due(now_bucket) {
                        return changed;
                    }
                    if self.counter_c > 0xBB {
                        self.phase = Phase::Done;
                        continue;
                    }
                    self.hold_iteration();
                    self.phase = Phase::Hold { waiting: true };
                }
            }
        }
    }

    fn enter_hold(&mut self) {
        self.phase = Phase::Hold { waiting: false };
    }

    fn hold_iteration(&mut self) {
        if self.counter_c > 47 && self.counter_c < 150 {
            self.counter_c = 150;
        }
        self.frame += 1;
        self.counter_c += 1;
    }

    pub(crate) fn instances(
        &self,
        font: &BitFont,
        viewport: CreditsViewport,
    ) -> Vec<SpriteInstance> {
        let mut out = Vec::new();
        for line in &self.lines {
            let x = viewport.scissor.x as f32
                + line_x(0, line.width, line.flags) as f32 * viewport.scale;
            out.extend(font.build_text(
                &line.text,
                x,
                line.y as f32 * viewport.scale,
                viewport.scale,
                TEXT_DEPTH,
                CREDITS_TEXT_RGB,
                [0.0, 0.0],
            ));
        }
        out
    }
}

pub(crate) struct CreditsRollSession {
    pub(crate) roll: CreditsRoll,
    pub(crate) saved_score_volume: f32,

    pub(crate) last_drawn: Vec<SpriteInstance>,
    pub(crate) return_to: CreditsReturn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreditsReturn {

    MoviesAndCredits,

    MainMenu,
}

fn line_x(box_x: i32, width: i32, flags: CreditsLayoutFlags) -> i32 {
    if flags.centered() {
        box_x + (CREDITS_BOX_WIDTH - width + 1) / 2
    } else if flags.right() {
        box_x + CREDITS_BOX_WIDTH - width - 1
    } else {
        box_x
    }
}

pub(crate) fn wall_bucket(wall_ms: u64) -> u64 {
    wall_ms >> 4
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    fn line(text: &str, y: i32) -> CreditLine {
        CreditLine {
            text: text.into(),
            column: 7,
            y,
            flags: CreditsLayoutFlags(0x168),
        }
    }

    fn font() -> BitFont {
        crate::render::bit_font::tests::make_test_font(&[(u16::from(b'A'), 6)], 4)
    }

    fn ys(roll: &CreditsRoll) -> Vec<i32> {
        roll.lines.iter().map(|line| line.y).collect()
    }

    #[test]
    fn first_frame_scrolls_immediately_then_waits_two_buckets() {
        let mut roll = CreditsRoll::new(vec![line("A", 602)], &font(), 100);
        assert_eq!(ys(&roll), [600]);
        assert!(!roll.advance(101));
        assert!(roll.advance(102));
        assert_eq!(ys(&roll), [598]);

        assert!(roll.advance(108));
        assert_eq!(ys(&roll), [592]);
    }

    #[test]
    fn scroll_rate_matches_the_timed_retail_capture() {

        let mut roll = CreditsRoll::new(vec![line("A", 20_000)], &font(), 0);
        let start = ys(&roll)[0];
        let buckets_per_second = 1000 / 16;
        roll.advance(178 * buckets_per_second);
        let travelled = start - ys(&roll)[0];
        let seconds = f64::from(178 * buckets_per_second as i32) * 16.0 / 1000.0;
        let rate = f64::from(travelled) / seconds;
        assert!((rate - 62.499).abs() < 0.1, "{rate} px/s");
    }

    #[test]
    fn other_input_ends_one_wait_early_and_escape_ends_the_roll() {
        let mut roll = CreditsRoll::new(vec![line("A", 602)], &font(), 0);
        roll.push_input(CreditsInput::Other);
        assert!(roll.advance(0));
        assert_eq!(ys(&roll), [598]);
        roll.push_input(CreditsInput::Escape);
        roll.push_input(CreditsInput::Other);
        roll.advance(0);
        assert!(roll.finished(), "the pending release collapses the hold");
    }

    #[test]
    fn escape_without_further_input_runs_the_hold_on_schedule() {
        let mut roll = CreditsRoll::new(vec![line("A", 602)], &font(), 0);
        roll.push_input(CreditsInput::Escape);
        roll.advance(0);
        assert!(!roll.finished());

        roll.advance(2 * 86 - 1);
        assert!(!roll.finished());
        roll.advance(2 * 86);
        assert!(roll.finished());
    }

    #[test]
    fn at_most_one_line_is_deleted_per_frame_and_earlier_siblings_skip_the_step() {
        let mut roll = CreditsRoll::new(vec![line("A", -17), line("A", -17)], &font(), 0);

        assert_eq!(ys(&roll), [-19, -19]);
        roll.advance(2);

        assert_eq!(ys(&roll), [-19]);
        roll.advance(4);
        assert_eq!(roll.lines.len(), 0);
    }

    #[test]
    fn alignment_matches_the_native_line_painter() {
        let box_x = CreditsViewport::new(800, 600).scissor.x as i32;
        assert_eq!(box_x, 140);
        assert_eq!(line_x(box_x, 100, CreditsLayoutFlags(0x168)), 140 + 210);
        assert_eq!(line_x(box_x, 101, CreditsLayoutFlags(0x168)), 140 + 210);
        assert_eq!(line_x(box_x, 100, CreditsLayoutFlags(0x268)), 140 + 419);
        assert_eq!(line_x(box_x, 100, CreditsLayoutFlags(0x68)), 140);

        assert_eq!(CreditsViewport::new(640, 480).scissor.x, 60);
    }

    #[test]
    fn credits_scale_glyphs_line_spacing_clip_and_scroll_together() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[('글' as u16, 12), (u16::from(b'A'), 6)],
            4,
        );
        let draw = |width, height| {
            let viewport = CreditsViewport::new(width, height);
            let lines = crate::ui::movies_credits_shell::parse_credits(
                b"    {TITLE}\r    A\r\n",
                viewport.surface_height,
                &|_| "글".into(),
            );
            let mut roll = CreditsRoll::new(lines, &font, 0);
            roll.advance(20);
            let before = roll.instances(&font, viewport);
            roll.advance(22);
            (viewport, before, roll.instances(&font, viewport))
        };
        let (base_view, base, base_next) = draw(800, 600);
        assert_eq!(base.len(), 2);
        for (width, height, factor) in [(1200, 900, 1.5), (1600, 1200, 2.0)] {
            let (view, grown, next) = draw(width, height);
            assert_eq!(view.surface_height, base_view.surface_height);
            assert_eq!(view.scissor.x, (base_view.scissor.x as f32 * factor) as u32);
            assert_eq!(view.scissor.w, (base_view.scissor.w as f32 * factor) as u32);
            assert_eq!(view.fade_rows, (base_view.fade_rows as f32 * factor) as u32);
            for ((original, scaled), (original_next, scaled_next)) in
                base.iter().zip(&grown).zip(base_next.iter().zip(&next))
            {
                assert_eq!(scaled.size, original.size.map(|v| v * factor));
                assert_eq!(scaled.position, original.position.map(|v| v * factor));
                assert_eq!(
                    scaled.position[1] - scaled_next.position[1],
                    (original.position[1] - original_next.position[1]) * factor,
                );
            }
        }
    }

    #[test]
    fn credits_keep_retail_640_size_and_full_window_entry_height() {
        let retail = CreditsViewport::new(640, 480);
        assert_eq!(retail.scale, 1.0);
        assert_eq!(retail.surface_height, 480);
        assert_eq!(
            (retail.scissor.x, retail.scissor.w, retail.fade_rows),
            (60, 520, 32)
        );

        let tall = CreditsViewport::new(800, 900);
        assert_eq!(tall.surface_height, 900);
        assert_eq!((tall.scissor.y, tall.scissor.h), (0, 900));
    }
}
