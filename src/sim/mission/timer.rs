use serde::{Deserialize, Serialize};

use crate::sim::timer::CdTimer;

pub const SENTINEL: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MissionTimer {
    start_frame: u32,
    duration: u32,
}

impl MissionTimer {

    pub(crate) const fn start_frame(&self) -> u32 {
        self.start_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_start_frame_for_test(&mut self, start_frame: u32) {
        self.start_frame = start_frame;
    }

    pub(crate) const fn duration(&self) -> u32 {
        self.duration
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MissionDispatchTimer(CdTimer);

impl MissionDispatchTimer {

    #[inline]
    pub const fn at_frame(frame: u32) -> Self {
        Self(CdTimer::started(frame as i32, 0))
    }

    #[inline]
    pub const fn from_raw(start_frame: i32, delay: i32) -> Self {
        Self(CdTimer::from_raw(start_frame, delay))
    }

    #[inline]
    pub const fn start_frame(self) -> i32 {
        self.0.start_frame()
    }

    #[inline]
    pub const fn delay(self) -> i32 {
        self.0.duration()
    }

    #[inline]
    pub fn due(self, now: u32) -> bool {
        self.0.expired(now as i32)
    }

    #[inline]
    pub fn remaining_if_pending(self, now: u32) -> Option<i32> {
        let remaining = self.0.remaining(now as i32);
        (remaining != 0).then_some(remaining)
    }
}

impl Default for MissionTimer {
    fn default() -> Self {
        Self {
            start_frame: SENTINEL,
            duration: 0,
        }
    }
}

impl MissionTimer {
    #[inline]
    fn countdown(self) -> CdTimer {
        CdTimer::from_raw(self.start_frame as i32, self.duration as i32)
    }

    #[inline]
    pub fn armed(start_frame: u32, duration: u32) -> Self {
        Self {
            start_frame,
            duration,
        }
    }

    #[inline]
    pub fn due(self, now: u32) -> bool {
        self.countdown().expired(now as i32)
    }

    #[inline]
    pub fn defer(&mut self, now: u32, n: u32) {
        self.start_frame = now;
        self.duration = n;
    }

    #[inline]
    pub fn arm(&mut self, now: u32, n: u32) {
        self.defer(now, n);
    }

    #[cfg(test)]
    #[inline]
    pub fn clear(&mut self) {
        self.start_frame = SENTINEL;
        self.duration = 0;
    }

    #[cfg(test)]
    #[inline]
    pub fn is_armed(self) -> bool {
        self.start_frame != SENTINEL
    }

    #[inline]
    pub fn remaining(self, now: u32) -> u32 {
        self.countdown().remaining(now as i32).max(0) as u32
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn signed_dispatch_raw_fields_and_frame_bits_round_trip() {
        let raw = MissionDispatchTimer::from_raw(i32::MIN, i32::MAX);
        assert_eq!(raw.start_frame(), i32::MIN);
        assert_eq!(raw.delay(), i32::MAX);

        let high_bit_frame = MissionDispatchTimer::at_frame(0x8000_0000);
        assert_eq!(high_bit_frame.start_frame(), i32::MIN);
        assert_eq!(high_bit_frame.delay(), 0);
        assert!(high_bit_frame.due(0x8000_0000));
    }

    #[test]
    fn signed_dispatch_unanchored_start_is_due_only_on_a_zero_delay() {

        let live = MissionDispatchTimer::from_raw(-1, i32::MAX);
        assert!(!live.due(0));
        assert!(!live.due(u32::MAX));
        assert_eq!(live.remaining_if_pending(0), Some(i32::MAX));
        assert_eq!(live.remaining_if_pending(u32::MAX), Some(i32::MAX));

        let expired = MissionDispatchTimer::from_raw(-1, 0);
        assert!(expired.due(0));
        assert!(expired.due(u32::MAX));
        assert_eq!(expired.remaining_if_pending(0), None);
    }

    #[test]
    fn wraparound_delta_is_correct() {

        let t = MissionTimer::armed(u32::MAX - 2, 5);
        assert!(t.due(2));
        assert!(!t.due(1));
    }
}
