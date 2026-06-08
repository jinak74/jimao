use super::*;
use crate::sim::rng::{MainRng, SimRng, trace_draws};
use serde_json::Value;
use std::sync::OnceLock;

pub(super) fn retained_draws(main: &MainRng) -> PlaybackDraws {
    let main = main.draws();
    PlaybackDraws::new(move |low, high| main.ranged(low, high))
}

type RangeLog = std::sync::Arc<std::sync::Mutex<Vec<(i32, i32, i32)>>>;

pub(super) fn recorded_draws(main: &MainRng) -> (PlaybackDraws, RangeLog) {
    let main = main.draws();
    let ranges = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = std::sync::Arc::clone(&ranges);
    (
        PlaybackDraws::new(move |low, high| {
            let value = main.ranged(low, high);
            if low != high {
                log.lock().unwrap().push((low, high, value));
            }
            value
        }),
        ranges,
    )
}
