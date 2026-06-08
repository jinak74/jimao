use super::Simulation;
use crate::sim::rng::SimRng;

impl Simulation {

    pub fn separate_turn_streams(&mut self, on: bool) {
        separate_turn_streams(&mut self.turn_streams, on)
    }
}

pub fn separate_turn_streams(turn_streams: &mut bool, on: bool) {
    *turn_streams = on;
}

impl Simulation {

    pub fn turn_streams_separate(&self) -> bool {
        *self.turn_streams
    }
}

pub(super) fn begin_turn_streams(rng: &mut SimRng, turn_streams: bool, binary_frame: u32) {
    if turn_streams {
        let frame = binary_frame;
        rng.begin_turn_streams(frame);
    }
}

pub(super) fn end_turn_streams(rng: &mut SimRng, turn_streams: bool) {
    if turn_streams {
        rng.end_turn_streams();
    }
}

pub(super) fn enter_turn_stream(rng: &mut SimRng, turn_streams: bool, id: u64) {
    if turn_streams {
        rng.enter_turn(id);
    }
}

pub(super) fn leave_turn_stream(rng: &mut SimRng, turn_streams: bool, id: u64) {
    if turn_streams {
        debug_assert!(
            rng.has_turn_key(),
            "object {id}'s turn replaced the Scenario stream"
        );
        rng.leave_turn(id);
    }
}
