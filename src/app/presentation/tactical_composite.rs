#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompositeCadence {

    PerMainTick,

    PerDraw,
}

const MAX_STEPS_PER_DRAW: u64 = 8;

#[derive(Debug, Default)]
pub(crate) struct TacticalComposite {
    ticks: u64,
    shown: u64,
    clock_ms: u64,
    animated: bool,
}

impl TacticalComposite {

    pub(crate) fn note_main_tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
    }

    pub(crate) fn begin_draw(
        &mut self,
        cadence: CompositeCadence,
        wall_ms: u64,
        chrono_holds: bool,
    ) -> u32 {
        let owed = self.ticks.wrapping_sub(self.shown);
        self.shown = self.ticks;
        let steps = match cadence {
            CompositeCadence::PerDraw => 1,
            CompositeCadence::PerMainTick if chrono_holds => 0,
            CompositeCadence::PerMainTick => owed.min(MAX_STEPS_PER_DRAW),
        };
        if steps > 0 {
            self.clock_ms = wall_ms;
        }
        steps as u32
    }

    pub(crate) fn ticks(&self) -> u64 {
        self.ticks
    }

    pub(crate) fn clock_ms(&self) -> u64 {
        self.clock_ms
    }

    pub(crate) fn record_contents(&mut self, animated: bool) {
        self.animated = animated;
    }

    pub(crate) fn animated(&self) -> bool {
        self.animated
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn begin_draw_steps_owed_ticks_up_to_the_catch_up_limit() {
        let mut composite = TacticalComposite::default();
        for _ in 0..9 {
            composite.note_main_tick();
        }
        assert_eq!(
            composite.begin_draw(CompositeCadence::PerMainTick, 100, false),
            8
        );
        assert_eq!(
            composite.begin_draw(CompositeCadence::PerMainTick, 117, false),
            0
        );
        assert_eq!(composite.clock_ms(), 100);
        composite.note_main_tick();
        assert_eq!(
            composite.begin_draw(CompositeCadence::PerMainTick, 133, true),
            0
        );
        assert_eq!(
            composite.begin_draw(CompositeCadence::PerMainTick, 150, false),
            0,
            "the chrono screen dropped its tick"
        );
        assert_eq!(
            composite.begin_draw(CompositeCadence::PerDraw, 166, true),
            1
        );
        assert_eq!(composite.clock_ms(), 166);
        assert_eq!(composite.ticks(), 10);
    }
}
