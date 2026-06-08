use super::ScenarioSession;
use crate::sim::timer::{CdTimer, PAUSED_START_FRAME};

#[derive(Debug, Clone, Copy)]
pub(crate) enum ScenarioTimerAction {
    Start,
    Stop,
    Set(i32),
    Extend(i32),
    Shorten(i32),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct ScenarioCountdown {
    timer: CdTimer,
    caption: String,
    #[serde(default)]
    inherit: bool,
}

impl ScenarioCountdown {
    pub(super) fn new(inherit: bool) -> Self {
        Self {
            inherit,
            ..Self::default()
        }
    }

    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

impl ScenarioSession {

    pub(crate) fn campaign_countdown_frames(&self) -> i32 {
        self.scenario_countdown
            .timer
            .remaining(self.binary_frame as i32)
    }

    pub(crate) fn inherit_campaign_countdown(&mut self, frames: i32) {
        if self.scenario_countdown.inherit && frames > 0 {
            self.scenario_countdown
                .timer
                .start(self.binary_frame as i32, frames);
        }
    }

    pub(crate) fn change_scenario_timer(&mut self, action: ScenarioTimerAction) {
        let now = self.binary_frame as i32;
        let state = &mut self.scenario_countdown;
        match action {
            ScenarioTimerAction::Start => state.timer.resume(now),
            ScenarioTimerAction::Stop => state.timer.pause(now),
            ScenarioTimerAction::Set(seconds) => {
                state.timer.start(now, seconds.wrapping_mul(15));
                state.caption.clear();
            }
            ScenarioTimerAction::Extend(seconds) => {
                let frames = state
                    .timer
                    .remaining(now)
                    .wrapping_add(seconds.wrapping_mul(15));
                state.timer.start(now, frames);
            }
            ScenarioTimerAction::Shorten(seconds) => {
                let left = state.timer.remaining(now);
                let delta = seconds.wrapping_mul(15);
                let frames = if left <= delta {
                    0
                } else {
                    left.wrapping_sub(delta)
                };
                state.timer.start(now, frames);
            }
        }
    }

    pub(crate) fn set_scenario_timer_caption(&mut self, caption: &str) {
        self.scenario_countdown.caption.clear();
        self.scenario_countdown.caption.push_str(caption);
    }

    pub(crate) fn scenario_timer_elapsed(&self) -> bool {
        self.scenario_countdown.timer.start_frame() != PAUSED_START_FRAME
            && self
                .scenario_countdown
                .timer
                .expired(self.binary_frame as i32)
    }

    pub(crate) fn finish_scenario_timer_poll(&mut self) {
        if self.scenario_timer_elapsed() {
            self.change_scenario_timer(ScenarioTimerAction::Stop);
        }
    }

    pub fn scenario_timer_view(&self) -> Option<(i32, &str)> {
        let state = &self.scenario_countdown;
        (state.timer.start_frame() != PAUSED_START_FRAME).then(|| {
            (
                state.timer.remaining(self.binary_frame as i32),
                state.caption.as_str(),
            )
        })
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::Simulation;

    #[test]
    fn scenario_timer_snapshot_keeps_paused_caption_and_remaining_time() {
        let mut sim = Simulation::new();
        let initial_hash = sim.state_hash();
        sim.session.binary_frame = 123;
        sim.session
            .change_scenario_timer(ScenarioTimerAction::Set(120));
        sim.session.set_scenario_timer_caption("DESC:SOV1");
        sim.session.binary_frame = 423;
        sim.session.change_scenario_timer(ScenarioTimerAction::Stop);
        assert_ne!(sim.state_hash(), initial_hash);
        let bytes = GameSnapshot::save(&sim, 0, 0, "scenario_timer", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored.session.scenario_countdown,
            sim.session.scenario_countdown
        );
        restored.session.binary_frame = 5000;
        assert_eq!(restored.session.scenario_timer_view(), None);
        assert!(!restored.session.scenario_timer_elapsed());
        restored
            .session
            .change_scenario_timer(ScenarioTimerAction::Start);
        assert_eq!(
            restored.session.scenario_timer_view(),
            Some((1500, "DESC:SOV1"))
        );
        restored.session.binary_frame = 6500;
        assert!(restored.session.scenario_timer_elapsed());
        restored.session.set_scenario_timer_caption("");
        assert_eq!(restored.session.scenario_timer_view(), Some((0, "")));
    }
}
