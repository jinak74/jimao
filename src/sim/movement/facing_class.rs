use crate::sim::timer::CdTimer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotationDirection {
    Positive,
    Negative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FacingClass {

    current: u16,

    prev: u16,

    start_frame: Option<u32>,

    duration_frames: u16,

    rot_per_frame: u16,
}

impl FacingClass {

    pub fn new(initial: u16, rot: impl Into<i32>) -> Self {
        let mut fc = Self {
            current: initial,
            prev: initial,
            start_frame: None,
            duration_frames: 0,
            rot_per_frame: 0,
        };
        fc.set_rot(rot);
        fc
    }

    pub(crate) fn with_rate_of(initial: u16, rate_source: &Self) -> Self {
        let mut fc = Self::new(initial, 0);
        fc.rot_per_frame = rate_source.rot_per_frame;
        fc
    }

    pub fn set_rot(&mut self, rot: impl Into<i32>) {
        self.rot_per_frame = Self::rate_from_rot(rot.into()) as u16;
    }

    pub(crate) fn rate_from_rot(rot: i32) -> i16 {
        (u16::from(rot.min(127) as u8) << 8) as i16
    }

    pub fn destination(&self) -> u16 {
        self.current
    }

    pub fn rot_per_frame(&self) -> u16 {
        self.rot_per_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn timer_start_frame(&self) -> Option<u32> {
        self.start_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn start_word(&self) -> u16 {
        self.prev
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn timer_duration(&self) -> u16 {
        self.duration_frames
    }

    pub fn current(&self, binary_frame: u32) -> u16 {
        if (self.rot_per_frame as i16) <= 0 {
            return self.current;
        }
        let remaining = self.remaining_frames(binary_frame);
        if remaining == 0 {
            return self.current;
        }

        let diff: i16 = self.current.wrapping_sub(self.prev) as i16;

        let step_size: u16 = diff.unsigned_abs() / self.rot_per_frame;
        if step_size < 1 {
            return self.current;
        }

        let per_step: i32 = (diff as i32) / (step_size as i32);
        let delta = per_step.wrapping_mul(remaining);
        i32::from(self.current).wrapping_sub(delta) as u16
    }

    pub fn current_ares(&self, binary_frame: u32) -> u16 {
        if (self.rot_per_frame as i16) <= 0 {
            return self.current;
        }
        let remaining = self.remaining_frames(binary_frame);
        if remaining == 0 {
            return self.current;
        }
        let diff = i32::from(self.current.wrapping_sub(self.prev) as i16);
        let steps = diff.unsigned_abs() / u32::from(self.rot_per_frame);

        let steps = i32::from(steps as u16 as i16);
        if steps <= 0 {
            return self.current;
        }

        let delta = diff.wrapping_mul(remaining) / steps;
        i32::from(self.current).wrapping_sub(delta) as u16
    }

    pub fn set(&mut self, new_target: u16, binary_frame: u32) -> bool {
        if new_target == self.current {
            return false;
        }
        if (self.rot_per_frame as i16) > 0 {

            self.prev = self.current(binary_frame);
        } else {
            self.prev = self.current;
        }
        self.current = new_target;
        if (self.rot_per_frame as i16) > 0 {
            let diff: i16 = self.current.wrapping_sub(self.prev) as i16;
            self.duration_frames = diff.unsigned_abs() / self.rot_per_frame;
            self.start_frame = Some(binary_frame);
        }
        true
    }

    pub fn snap(&mut self, new_target: u16, binary_frame: u32) -> bool {
        let animated = self.current(binary_frame);
        if animated == new_target {
            self.start_frame = Some(binary_frame);
            self.duration_frames = 0;
            return false;
        }
        self.current = new_target;
        self.prev = new_target;
        self.start_frame = Some(binary_frame);
        self.duration_frames = 0;
        true
    }

    pub fn is_rotating(&self, binary_frame: u32) -> bool {
        (self.rot_per_frame as i16) > 0 && self.remaining_frames(binary_frame) != 0
    }

    pub fn rotation_direction_at(&self, binary_frame: u32) -> Option<RotationDirection> {
        if !self.is_rotating(binary_frame) {
            return None;
        }
        match self.current.wrapping_sub(self.prev) as i16 {
            delta if delta > 0 => Some(RotationDirection::Positive),
            delta if delta < 0 => Some(RotationDirection::Negative),
            _ => None,
        }
    }

    fn remaining_frames(&self, binary_frame: u32) -> i32 {
        let timer = match self.start_frame {
            Some(start) => CdTimer::from_raw(start as i32, i32::from(self.duration_frames)),
            None => CdTimer::from_raw(-1, 0),
        };
        timer.remaining(binary_frame as i32)
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    fn replay(
        corpus: &'static str,
        mut check: impl FnMut(&FacingClass, u32, Option<bool>, &serde_json::Value, &str),
    ) {
        let rows: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text(corpus)).unwrap();
        for row in rows.as_array().unwrap() {
            let input = &row["input"];
            let mut facing = FacingClass::new(0, input["rot"].as_i64().unwrap() as i32);
            facing.snap(
                input["initial"].as_u64().unwrap() as u16,
                input["start"].as_u64().unwrap() as u32,
            );
            for (operation, expected) in input["operations"]
                .as_array()
                .unwrap()
                .iter()
                .zip(row["observations"].as_array().unwrap())
            {
                let frame = operation["frame"].as_u64().unwrap() as u32;
                let value = operation["value"].as_i64().unwrap() as i32;
                let result = match operation["kind"].as_str().unwrap() {
                    "rate" => {
                        facing.set_rot(value);
                        None
                    }
                    "set" => Some(facing.set(value as u16, frame)),
                    "snap" => Some(facing.snap(value as u16, frame)),
                    "sample" => None,
                    kind => panic!("unknown facing operation {kind}"),
                };
                check(
                    &facing,
                    frame,
                    result,
                    expected,
                    &format!("input={input}, operation={operation}"),
                );

                let saved = serde_json::to_vec(&facing).unwrap();
                let restored: FacingClass = serde_json::from_slice(&saved).unwrap();
                assert_eq!(facing, restored);
                facing = restored;
            }
        }
    }

    #[test]
    fn set_rot_clamps_at_0x7f() {
        let mut fc = FacingClass::new(0, 0);
        fc.set_rot(0x7E);
        assert_eq!(fc.rot_per_frame(), 0x7E00);
        fc.set_rot(0x7F);
        assert_eq!(fc.rot_per_frame(), 0x7F00);
        fc.set_rot(0xFF);
        assert_eq!(fc.rot_per_frame(), 0x7F00);
        fc.set_rot(200);
        assert_eq!(fc.rot_per_frame(), 0x7F00);
    }

    #[test]
    fn gsi_05_07_same_target_snap_restarts_timer_epoch() {
        let mut fc = mid_rotation(0, 0x4000, 10, 16, 4);
        assert_eq!(fc.current(26), 0x4000);

        assert!(!fc.snap(0x4000, 77));

        assert_eq!(fc.start_frame, Some(77));
        assert_eq!(fc.duration_frames, 0);
        assert!(!fc.is_rotating(77));
        assert_eq!(fc.current(77), 0x4000);
    }

    fn mid_rotation(
        prev: u16,
        current: u16,
        start: u32,
        duration: u16,
        rot_byte: u8,
    ) -> FacingClass {
        let mut fc = FacingClass::new(current, rot_byte);
        fc.prev = prev;
        fc.start_frame = Some(start);
        fc.duration_frames = duration;
        fc
    }

    #[test]
    fn current_returns_destination_when_elapsed_exceeds_duration() {

        let fc = mid_rotation(0, 12800, 0, 10, 5);
        assert_eq!(fc.current(10), 12800);
        assert_eq!(fc.current(15), 12800);
        assert_eq!(fc.current(100), 12800);
    }

    #[test]
    fn current_interpolates_linearly() {

        let fc = mid_rotation(0, 12800, 0, 10, 5);
        assert_eq!(fc.current(0), 0);
        assert_eq!(fc.current(1), 1280);
        assert_eq!(fc.current(5), 6400);
        assert_eq!(fc.current(9), 11520);
    }

    #[test]
    fn current_non_multiple_arc_lands_on_prev_at_start() {

        let fc = mid_rotation(0, 12900, 0, 10, 5);

        assert_eq!(fc.current(0), 0);

        assert_ne!(fc.current(0), 100);

        assert_eq!(fc.current(10), 12900);

        assert_eq!(fc.current(5), 12900 - 1290 * 5);
    }

    #[test]
    fn current_snaps_when_step_size_below_one() {

        let fc = mid_rotation(0, 100, 0, 0, 5);
        assert_eq!(fc.current(0), 100);
    }

    #[test]
    fn current_handles_wrap_around_short_path() {

        let fc = mid_rotation(0xFF00, 0x0100, 0, 2, 1);

        assert_eq!(fc.current(0), 0xFF00);

        assert_eq!(fc.current(1), 0x0000);

        assert_eq!(fc.current(2), 0x0100);
    }

    #[test]
    fn current_uses_signed_wrapping_frame_elapsed() {
        let fc = mid_rotation(0, 12_800, u32::MAX - 1, 10, 5);

        assert_eq!(fc.current(1), 3_840);
        assert!(fc.is_rotating(1));
        assert_eq!(fc.current(8), 12_800);
        assert!(!fc.is_rotating(8));
    }

    #[test]
    fn non_multiple_arc_preserves_start_remainder() {
        let mut fc = FacingClass::new(0, 5);
        fc.set(0x4000, 100);

        assert_eq!(fc.duration_frames, 12);
        assert_eq!(fc.current(100), 4);
        assert_eq!(fc.current(101), 1_369);
        assert_eq!(fc.current(111), 15_019);
        assert_eq!(fc.current(112), 0x4000);
    }

    #[test]
    fn set_and_check_same_frame_yields_zero_elapsed() {

        let mut fc = FacingClass::new(0, 5);
        let changed = fc.set(12800, 100);
        assert!(changed);
        assert_eq!(fc.start_frame, Some(100));
        assert_eq!(fc.duration_frames, 10);

        assert_eq!(fc.current(100), 0);
        assert!(fc.is_rotating(100));
    }

    #[test]
    fn set_snapshots_animated_into_prev_mid_rotation() {
        let mut fc = FacingClass::new(0, 5);
        fc.set(12800, 0);

        assert_eq!(fc.current(5), 6400);
        fc.set(25600, 5);

        assert_eq!(fc.prev, 6400);
        assert_eq!(fc.destination(), 25600);
        assert_eq!(fc.start_frame, Some(5));

        assert_eq!(fc.duration_frames, 15);
    }

    #[test]
    fn snap_writes_both_current_and_prev() {
        let mut fc = FacingClass::new(0, 5);
        fc.snap(12800, 10);
        assert_eq!(fc.current, 12800);
        assert_eq!(fc.prev, 12800);
        assert_eq!(fc.duration_frames, 0);
        assert_eq!(fc.current(10), 12800);
    }

    #[test]
    fn is_rotating_true_during_rotation_false_after() {
        let mut fc = FacingClass::new(0, 5);
        fc.set(12800, 0);
        assert!(fc.is_rotating(0));
        assert!(fc.is_rotating(5));
        assert!(fc.is_rotating(9));
        assert!(!fc.is_rotating(10));
        assert!(!fc.is_rotating(100));
    }
}
