use crate::sim::timer::CdTimer;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum DoorPhase {
    #[default]
    ClosedStable,
    Opening,
    OpenStable,
    Closing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct DoorClass {
    timer: CdTimer,
    total_ticks: i32,
    phase: DoorPhase,
}

impl Default for DoorClass {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl DoorClass {
    pub(crate) const fn at_frame(frame: u32) -> Self {
        Self {
            timer: CdTimer::started(frame as i32, 0),
            total_ticks: 0,
            phase: DoorPhase::ClosedStable,
        }
    }

    pub(crate) const fn phase(self) -> DoorPhase {
        self.phase
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn timer_fields(self) -> (i32, i32, i32) {
        (
            self.timer.start_frame(),
            self.timer.duration(),
            self.total_ticks,
        )
    }

    pub(crate) fn open(&mut self, ticks: u32, frame: u32) {
        if self.phase != DoorPhase::OpenStable {
            self.start(ticks, frame, DoorPhase::Opening);
        }
    }

    pub(crate) fn close(&mut self, ticks: u32, frame: u32) {
        if self.phase != DoorPhase::ClosedStable {
            self.start(ticks, frame, DoorPhase::Closing);
        }
    }

    fn start(&mut self, ticks: u32, frame: u32, phase: DoorPhase) {
        self.total_ticks = ticks as i32;
        self.timer.start(frame as i32, ticks as i32);
        self.phase = phase;
    }

    pub(crate) fn reverse(&mut self, frame: u32) {
        let phase = match self.phase {
            DoorPhase::Opening => DoorPhase::Closing,
            DoorPhase::Closing => DoorPhase::Opening,
            _ => return,
        };
        let duration = self
            .total_ticks
            .wrapping_sub(self.timer.remaining(frame as i32));
        self.timer = CdTimer::from_raw(self.timer.start_frame(), duration);
        self.phase = phase;
    }

    pub(crate) fn draw_progress(self, frame: u32) -> f64 {
        if !matches!(self.phase, DoorPhase::Opening | DoorPhase::Closing) || self.total_ticks == 0 {
            return 1.0;
        }
        let done = self
            .total_ticks
            .wrapping_sub(self.timer.remaining(frame as i32));
        f64::from(done) / f64::from(self.total_ticks)
    }

    pub(crate) fn rests(&self) -> bool {
        !matches!(self.phase, DoorPhase::Opening | DoorPhase::Closing)
    }

    pub(crate) fn advances(&self, frame: u32) -> bool {
        matches!(self.phase, DoorPhase::Opening | DoorPhase::Closing)
            && self.timer.expired(frame as i32)
    }

    pub(crate) fn advance(&mut self, frame: u32) {
        if self.advances(frame) {
            self.phase = match self.phase {
                DoorPhase::Opening => DoorPhase::OpenStable,
                DoorPhase::Closing => DoorPhase::ClosedStable,
                stable => stable,
            };
        }
    }
}
