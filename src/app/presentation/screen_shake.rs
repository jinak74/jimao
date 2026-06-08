#[derive(Debug, Default)]
pub(crate) struct ScreenShakeState {
    offset_px: [i32; 2],

    last_presented_offset_px: [i32; 2],
}

impl ScreenShakeState {

    fn input_event(&mut self, binary_frame: u32) -> [i32; 2] {
        if binary_frame & 1 == 0 {
            self.offset_px[0] = decay_axis(self.offset_px[0]);
            self.offset_px[1] = decay_axis(self.offset_px[1]);
        }
        self.offset_px
    }

    pub(crate) fn service_offset_snapshot(
        &mut self,
        input_frame: Option<u32>,
        render_before_input: bool,
    ) -> [i32; 2] {
        match input_frame {
            Some(frame) if render_before_input => {
                let snapshot = self.offset_px;
                self.input_event(frame);
                snapshot
            }
            Some(frame) => self.input_event(frame),
            None => self.last_presented_offset_px,
        }
    }

    pub(crate) fn decays_at(&self, binary_frame: u32) -> bool {
        binary_frame & 1 == 0 && self.offset_px != [0, 0]
    }

    pub(crate) fn record_presented(&mut self, offset_px: [i32; 2]) {
        self.last_presented_offset_px = offset_px;
    }

    pub(crate) fn reset_for_scenario(&mut self) {
        self.offset_px = [0, 0];
        self.last_presented_offset_px = [0, 0];
    }

    pub(crate) fn apply_updates(&mut self, updates: &[crate::sim::combat::ScreenShakeUpdate]) {
        for update in updates {
            if let Some(x) = update.x {
                self.offset_px[0] = x;
            }
            if let Some(y) = update.y {
                self.offset_px[1] = y;
            }
        }
    }
}

fn decay_axis(value: i32) -> i32 {
    if value > 0 {
        1 - value
    } else if value < 0 {
        -1 - value
    } else {
        0
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::ScreenShakeState;
    use crate::sim::combat::ScreenShakeUpdate;

    #[test]
    fn screen_shake_input_snapshot_matches_native_prelogic_phase() {
        let mut shake = ScreenShakeState::default();

        assert_eq!(shake.service_offset_snapshot(Some(11), false), [0, 0]);
        shake.apply_updates(&[
            ScreenShakeUpdate {
                x: Some(10),
                y: Some(-4),
            },

            ScreenShakeUpdate {
                x: None,
                y: Some(5),
            },
        ]);

        let first_paused_snapshot = shake.service_offset_snapshot(Some(12), true);
        assert_eq!(first_paused_snapshot, [10, 5]);
        assert_eq!(shake.offset_px, [-9, -4]);
        shake.record_presented(first_paused_snapshot);

        let repeated_paused_snapshot = shake.service_offset_snapshot(Some(12), true);
        assert_eq!(repeated_paused_snapshot, [-9, -4]);
        assert_eq!(shake.offset_px, [8, 3]);
        shake.record_presented(repeated_paused_snapshot);

        assert_eq!(shake.service_offset_snapshot(None, false), [-9, -4]);
        assert_eq!(shake.offset_px, [8, 3]);

        assert_eq!(shake.service_offset_snapshot(Some(12), false), [-7, -2]);
    }

    #[test]
    fn a_paused_odd_frame_holds_the_shake_and_an_even_one_decays_it() {
        let mut shake = ScreenShakeState::default();
        assert!(!shake.decays_at(12));
        shake.apply_updates(&[ScreenShakeUpdate {
            x: Some(3),
            y: None,
        }]);
        assert!(!shake.decays_at(13));
        assert_eq!(shake.service_offset_snapshot(Some(13), true), [3, 0]);
        assert_eq!(shake.service_offset_snapshot(Some(13), true), [3, 0]);
        assert!(shake.decays_at(12));
        assert_eq!(shake.service_offset_snapshot(Some(12), true), [3, 0]);
        assert_eq!(shake.service_offset_snapshot(Some(12), true), [-2, 0]);
    }
}

#[cfg(all(test))]
mod npatch_reset_tests {
    use super::ScreenShakeState;
    use crate::sim::combat::ScreenShakeUpdate;

    #[test]
    fn npatch_the_scenario_reset_clears_a_mid_shake_offset() {
        let mut shake = ScreenShakeState::default();
        shake.apply_updates(&[ScreenShakeUpdate {
            x: Some(10),
            y: Some(-4),
        }]);
        shake.record_presented([10, -4]);
        shake.reset_for_scenario();
        assert_eq!(shake.offset_px, [0, 0]);
        assert_eq!(
            shake.service_offset_snapshot(None, false),
            [0, 0],
            "a focus-frozen redraw presents a steady frame"
        );
    }
}
