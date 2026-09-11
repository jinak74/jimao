use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::publish_relight_profile;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::trigger_runtime::TriggerEffect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChronoScreenCommand {
    Start,
    Draw { step: i32, duration: i32 },
    White,
    Pause,
    CaptureDestination,
    Finish,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct ChronoScreenState {
    phase: u8,
    remaining: i32,
    duration: i32,
    prior_input_locked: bool,
}

impl ChronoScreenState {
    pub(crate) const fn active(&self) -> bool {
        self.phase != 0
    }

    pub(crate) fn start(&mut self, duration: i32, prior_input_locked: bool) -> bool {
        if duration <= 0 {
            return false;
        }
        *self = Self {
            phase: 1,
            remaining: duration,
            duration,
            prior_input_locked,
        };
        true
    }

    pub(crate) fn step(&mut self) -> Vec<ChronoScreenCommand> {
        use ChronoScreenCommand::*;
        let mut commands = Vec::new();
        match self.phase {
            1 | 3 => {
                let step = if self.phase == 1 {
                    self.duration.wrapping_sub(self.remaining)
                } else {
                    self.remaining
                };
                commands.push(Draw {
                    step,
                    duration: self.duration,
                });
                self.remaining = self.remaining.wrapping_sub(1);
                if self.remaining == 0 {
                    if self.phase == 1 {
                        self.phase = 2;
                        self.remaining = 45;
                    } else {
                        self.phase = 0;
                        commands.push(Finish);
                    }
                }
            }
            2 => {
                commands.push(White);
                self.remaining = self.remaining.wrapping_sub(1);
                if self.remaining == 1 {
                    commands.push(Pause);
                }
                if self.remaining == 0 {
                    self.remaining = self.duration;
                    self.phase = 3;
                    commands.push(CaptureDestination);
                }
            }
            _ => {}
        }
        commands
    }

    pub(crate) const fn prior_input_locked(&self) -> bool {
        self.prior_input_locked
    }
}

impl crate::sim::scenario_session::ScenarioSession {

    pub(crate) fn process_chrono_screen_effect(&mut self) -> Vec<TriggerEffect> {
        let was_locked = self.input_locked();
        let commands = self.step_chrono_screen_state();
        let mut effects = Vec::with_capacity(commands.len());
        for command in commands {
            match command {
                ChronoScreenCommand::Pause => effects.extend(Vec::from(self.pause_scenario(0))),
                ChronoScreenCommand::Finish => effects.extend(Vec::from(self.resume_scenario())),
                _ => {}
            }
            effects.push(TriggerEffect::ChronoScreen { command });
            if command == ChronoScreenCommand::Finish && !self.chrono_screen().prior_input_locked()
            {
                effects.push(TriggerEffect::InputLockChanged {
                    locked: false,
                    was_locked,
                });
            }
        }
        effects
    }
}

impl crate::sim::scenario_session::ScenarioSession {

    pub(crate) fn start_chrono_screen_effect(
        &mut self,
        duration: i32,
        effects: &mut Vec<TriggerEffect>,
    ) {
        let was_locked = self.input_locked();
        if !self.start_chrono_screen_state(duration) {
            return;
        }
        effects.push(TriggerEffect::ChronoScreen {
            command: ChronoScreenCommand::Start,
        });
        effects.push(TriggerEffect::InputLockChanged {
            locked: true,
            was_locked,
        });
    }
}

pub(crate) fn start_chrono_screen(
    session: &mut crate::sim::scenario_session::ScenarioSession,
    lighting_sources: &mut LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    duration: i32,
    effects: &mut Vec<TriggerEffect>,
) {
    let was_active = session.chrono_screen().active();
    session.start_chrono_screen_effect(duration, effects);
    publish_chrono_screen_edge(
        &*session,
        lighting_sources,
        lightning_storm,
        psychic_dominator,
        was_active,
    );
}

pub(crate) fn step_chrono_screen(
    session: &mut crate::sim::scenario_session::ScenarioSession,
    lighting_sources: &mut LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) -> Vec<TriggerEffect> {
    let was_active = session.chrono_screen().active();
    let effects = session.process_chrono_screen_effect();
    publish_chrono_screen_edge(
        &*session,
        lighting_sources,
        lightning_storm,
        psychic_dominator,
        was_active,
    );
    effects
}

fn publish_chrono_screen_edge(
    session: &crate::sim::scenario_session::ScenarioSession,
    lighting_sources: &mut LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    was_active: bool,
) {
    if session.chrono_screen().active() != was_active {
        publish_relight_profile(
            session,
            lighting_sources,
            lightning_storm,
            psychic_dominator,
        );
    }
}

#[cfg(all(test, tests_sim_superweapon))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn assert_state(state: ChronoScreenState, native: &Value) {
        assert_eq!(i64::from(state.phase), native["phase"].as_i64().unwrap());
        assert_eq!(
            i64::from(state.remaining),
            native["remaining"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(state.duration),
            native["duration"].as_i64().unwrap()
        );
        assert_eq!(state.active(), native["active"].as_bool().unwrap());
    }

}
