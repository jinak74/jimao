use crate::sim::combat::fire_error::FireError;

#[cfg(all(test, tests_sim_a_b))]
#[path = "approach_range_tests.rs"]
mod approach_range_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "attack_mission_tests.rs"]
mod tests;

pub(crate) fn enter_attack_state(entity: &mut crate::sim::game_entity::GameEntity, state: u8) {
    if matches!(state, 0 | 1 | 3 | 10) && entity.mission_leaf.as_aircraft().is_some() {
        entity.mission_leaf.set_aircraft_action_latch(false);
    }
    if matches!(state, 1 | 3 | 10)
        && let Some(ammo) = entity.ammo_mut()
    {
        ammo.consume_release(state == 10);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Visit {
    pub state: u8,
    pub delay: i32,
    pub latch: Option<bool>,
}

impl Visit {
    fn to(state: u8, delay: i32) -> Self {
        Self {
            state,
            delay,
            latch: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StrikeFacts {

    pub state: u8,

    pub target: bool,

    pub ammo: i32,

    pub strafe: bool,

    pub fighter: bool,

    pub curley_shuffle: bool,

    pub weapon0_rof: i32,
    pub weapon0_range: i32,

    pub speed: i32,
}

pub(crate) trait StrikeHost {

    fn fire_error(&mut self) -> FireError;

    fn is_close(&mut self) -> bool;

    fn face_target(&mut self);

    fn release(&mut self);

    fn fire_at(&mut self);

    fn scatter(&mut self);

    fn assign_target_destination(&mut self);

    fn uncloak(&mut self);

    fn epilogue(&mut self) -> i32;

    fn ammo(&mut self) -> i32;
}

fn strafe_poll(facts: &StrikeFacts) -> Visit {
    if facts.ammo == 0 {
        Visit {
            state: 10,
            delay: 1,
            latch: Some(false),
        }
    } else {
        Visit::to(facts.state, 1)
    }
}

pub(crate) fn strike_leaves(state: u8, target: bool, ammo: i32) -> bool {
    !target || (state == 4 && ammo == 0)
}

pub(crate) fn strike_visit(facts: &StrikeFacts, host: &mut impl StrikeHost) -> Visit {
    use FireError::{Cloaked, Facing, Ok, Range, Rearm};
    if strike_leaves(facts.state, facts.target, facts.ammo) {
        return Visit::to(10, 1);
    }
    match facts.state {
        4 => {

            if !facts.strafe {
                host.face_target();
            }
            match host.fire_error() {

                Ok => {
                    host.release();
                    if facts.strafe {
                        Visit {
                            state: 6,
                            delay: facts.weapon0_rof,
                            latch: Some(true),
                        }
                    } else if facts.fighter {
                        Visit {
                            state: if host.ammo() > 0 { 1 } else { 10 },
                            delay: facts.weapon0_rof,
                            latch: Some(true),
                        }
                    } else {
                        Visit::to(5, 1)
                    }
                }

                Facing => {
                    if facts.ammo == 0 {
                        return Visit::to(10, 1);
                    }
                    let state = if !host.is_close() || facts.strafe {
                        1
                    } else if facts.fighter || !facts.curley_shuffle {
                        4
                    } else {
                        1
                    };
                    Visit::to(state, if facts.strafe { 45 } else { 1 })
                }
                Rearm => Visit::to(4, 1),

                Cloaked => {
                    host.uncloak();
                    Visit::to(4, 1)
                }

                _ => {
                    if facts.ammo == 0 {
                        Visit::to(10, 1)
                    } else if facts.strafe {
                        Visit::to(4, 1)
                    } else {
                        Visit::to(5, 1)
                    }
                }
            }
        }

        5 => {
            host.face_target();
            let shuffle = if facts.curley_shuffle { 1 } else { 4 };
            match host.fire_error() {

                Ok => {
                    host.fire_at();
                    host.scatter();
                    let state = if host.ammo() == 0 { 10 } else { shuffle };
                    Visit::to(state, host.epilogue())
                }

                Facing => {
                    if facts.ammo == 0 {
                        return Visit::to(10, host.epilogue());
                    }
                    let state = if host.is_close() && !facts.strafe {
                        shuffle
                    } else {
                        1
                    };
                    if facts.strafe {
                        Visit::to(state, 45)
                    } else {
                        Visit::to(state, host.epilogue())
                    }
                }
                Rearm => Visit::to(5, host.epilogue()),

                Cloaked => {
                    host.uncloak();
                    Visit::to(5, host.epilogue())
                }

                _ => {
                    if facts.ammo == 0 {
                        return Visit::to(10, host.epilogue());
                    }
                    let state = if host.is_close() { shuffle } else { 1 };
                    Visit::to(state, host.epilogue())
                }
            }
        }

        6..=8 => {
            match host.fire_error() {
                Ok | Facing | Cloaked => {}
                Range => host.assign_target_destination(),
                _ => return strafe_poll(facts),
            }
            host.fire_at();
            host.scatter();
            host.assign_target_destination();
            Visit::to(facts.state + 1, facts.weapon0_rof)
        }

        9 => match host.fire_error() {
            Ok | Facing | Range | Cloaked => {
                host.fire_at();
                host.scatter();
                Visit::to(3, state9_delay(facts.weapon0_range, facts.speed))
            }
            _ => strafe_poll(facts),
        },
        _ => unreachable!("strike_visit runs states 4..9"),
    }
}

pub(crate) fn state9_delay(range: i32, speed: i32) -> i32 {
    range.wrapping_add(0x400).checked_div(speed).unwrap_or(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExitFacts {
    pub ammo: i32,
    pub target: bool,

    pub leaves_map: bool,

    pub human: bool,

    pub airstrike: bool,
}

pub(crate) trait ExitHost {

    fn clear_target(&mut self);

    fn assign_edge_destination(&mut self);

    fn retreat(&mut self);

    fn enter_idle_mode(&mut self);
}

pub(crate) fn exit_visit(facts: &ExitFacts, host: &mut impl ExitHost) -> Visit {

    if facts.ammo != 0 && facts.target {
        return Visit::to(1, 1);
    }

    if facts.ammo == 0 && (facts.leaves_map || facts.human) {
        host.clear_target();
    }

    host.assign_edge_destination();
    if facts.airstrike && facts.ammo > 0 {
        host.retreat();
    } else {
        host.enter_idle_mode();
    }
    Visit {
        state: 10,
        delay: 1,
        latch: Some(false),
    }
}
