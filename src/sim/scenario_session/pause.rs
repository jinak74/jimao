use crate::sim::trigger_runtime::TriggerEffect;
use crate::sim::world::Simulation;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(super) struct ScenarioPause {
    depth: u32,
    timed: bool,
    prior_input_locked: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScenarioPauseChange {

    #[default]
    NoEffect,

    Pause {
        duration: i32,
        outermost: bool,
        lock_input: bool,
    },

    Resume { unlock_input: Option<bool> },
}

impl From<ScenarioPauseChange> for Vec<TriggerEffect> {
    fn from(change: ScenarioPauseChange) -> Self {
        match change {
            ScenarioPauseChange::NoEffect => Vec::new(),
            ScenarioPauseChange::Pause {
                duration,
                outermost,
                lock_input,
            } => {
                let mut effects = vec![TriggerEffect::ScenarioPause {
                    duration,
                    outermost,
                }];
                if lock_input {
                    effects.push(TriggerEffect::InputLockChanged {
                        locked: true,
                        was_locked: false,
                    });
                }
                effects
            }
            ScenarioPauseChange::Resume { unlock_input } => {
                let mut effects = Vec::new();
                if let Some(was_locked) = unlock_input {
                    effects.push(TriggerEffect::InputLockChanged {
                        locked: false,
                        was_locked,
                    });
                }
                effects.push(TriggerEffect::ScenarioResume);
                effects
            }
        }
    }
}

impl super::ScenarioSession {
    pub const fn scenario_paused(&self) -> bool {
        self.scenario_pause.depth != 0
    }

    pub const fn scenario_pause_timed(&self) -> bool {
        self.scenario_pause.timed
    }
}

impl super::ScenarioSession {

    pub(crate) fn pause_scenario(&mut self, duration: i32) -> ScenarioPauseChange {
        let pause = &mut self.scenario_pause;
        if duration != 0 {
            if pause.timed {
                return ScenarioPauseChange::Pause {
                    duration,
                    outermost: false,
                    lock_input: false,
                };
            }
            pause.timed = true;
        }
        let outermost = pause.depth == 0;
        pause.depth = pause.depth.wrapping_add(1);
        let mut lock_input = false;
        if outermost {
            pause.prior_input_locked = self.input_locked;
            if !pause.prior_input_locked {
                self.input_locked = true;
                lock_input = true;
            }
        }
        ScenarioPauseChange::Pause {
            duration,
            outermost,
            lock_input,
        }
    }

    pub(crate) fn resume_scenario(&mut self) -> ScenarioPauseChange {
        let pause = &mut self.scenario_pause;
        if pause.depth == 0 {
            return ScenarioPauseChange::NoEffect;
        }
        pause.depth = pause.depth.wrapping_sub(1);
        if pause.depth != 0 {
            return ScenarioPauseChange::NoEffect;
        }
        let mut unlock_input = None;
        if !pause.prior_input_locked {
            let was_locked = self.input_locked;
            self.input_locked = false;
            unlock_input = Some(was_locked);
        }
        ScenarioPauseChange::Resume { unlock_input }
    }

    pub(crate) fn expire_scenario_pause(&mut self) -> ScenarioPauseChange {
        if !self.scenario_pause.timed {
            return ScenarioPauseChange::NoEffect;
        }
        self.scenario_pause.timed = false;
        self.resume_scenario()
    }
}

impl Simulation {

    pub fn resume_scenario(&mut self) -> ScenarioPauseChange {
        self.session.resume_scenario()
    }
}
