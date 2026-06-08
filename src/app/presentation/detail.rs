use crate::rules::ruleset::DetailRules;
use crate::sim::timer::CdTimer;

#[derive(Debug)]
pub(crate) struct DetailState {
    logic_visits: u32,
    frame_rate: u32,
    total_logic_visits: u32,
    sample_count: u32,
    sample_timer: CdTimer,
    initialized: bool,
    reduced: bool,
    minimum: u32,
    buffer: u32,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct DetailObservation {
    frame_rate: u32,
    minimum: u32,
    buffer: u32,
    reduced: bool,
    logic_visits: u32,
    sample_start: i32,
    sample_duration: i32,
    initialized: bool,
}

impl Default for DetailState {
    fn default() -> Self {
        let rules = DetailRules::default();
        Self {

            logic_visits: 0,
            frame_rate: 0,
            total_logic_visits: 0,
            sample_count: 0,
            sample_timer: CdTimer::from_raw(0, 0),
            initialized: false,
            reduced: false,

            minimum: rules.min_frame_rate_normal as u32,
            buffer: rules.buffer_zone_width as u32,
        }
    }
}

impl DetailState {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn configure_normal(&mut self, rules: &DetailRules) {
        self.set_min_frame_rate(rules.min_frame_rate_normal);
        self.buffer = rules.buffer_zone_width as u32;
    }

    pub(crate) fn set_min_frame_rate(&mut self, minimum: i32) {
        self.minimum = minimum as u32;
    }

    pub(crate) fn record_logic_visit(&mut self) {
        self.logic_visits = self.logic_visits.wrapping_add(1);
    }

    pub(crate) fn throttle_tail(&mut self, wall_ms: u64) {
        let bucket = ((wall_ms as u32) >> 4) as i32;
        if !self.initialized {
            self.initialized = true;
            self.sample_timer.start(bucket, 0);
        }
        if !self.sample_timer.expired(bucket) {
            return;
        }

        self.frame_rate = self.logic_visits;
        self.logic_visits = 0;
        self.total_logic_visits = self.total_logic_visits.wrapping_add(self.frame_rate);
        self.sample_count = self.sample_count.wrapping_add(1);
        if self.total_logic_visits > i32::MAX as u32 {
            self.total_logic_visits = 0;
            self.sample_count = 0;
        }
        self.sample_timer.start(bucket, 60);
    }

    pub(crate) fn frame_rate(&self) -> u32 {
        self.frame_rate
    }

    pub(crate) fn average_frame_rate(&self) -> f64 {
        if self.sample_count == 0 {
            0.0
        } else {
            f64::from(self.total_logic_visits) / f64::from(self.sample_count)
        }
    }

    pub(crate) fn threshold_wraps(&self) -> bool {
        self.minimum.checked_add(self.buffer).is_none()
    }

    pub(crate) fn observation(&self) -> DetailObservation {
        DetailObservation {
            frame_rate: self.frame_rate,
            minimum: self.minimum,
            buffer: self.buffer,
            reduced: self.reduced,
            logic_visits: self.logic_visits,
            sample_start: self.sample_timer.start_frame(),
            sample_duration: self.sample_timer.duration(),
            initialized: self.initialized,
        }
    }

    pub(crate) fn minimum_frame_rate(&mut self) -> u32 {
        if self.reduced {
            let threshold = self.minimum.wrapping_add(self.buffer);
            if self.frame_rate < threshold {
                return threshold;
            }
            self.reduced = false;
            return self.minimum;
        }
        if self.frame_rate >= self.minimum {
            return self.minimum;
        }
        self.reduced = true;
        self.minimum.wrapping_add(self.buffer)
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn raw(input: &Value, key: &str, default: u32) -> u32 {
        input[key].as_u64().map_or(default, |value| value as u32)
    }

    fn initial_state(input: &Value) -> DetailState {
        let default = DetailState::new();
        DetailState {
            logic_visits: raw(input, "count", default.logic_visits),
            frame_rate: raw(input, "fps", default.frame_rate),
            total_logic_visits: raw(input, "total", default.total_logic_visits),
            sample_count: raw(input, "buckets", default.sample_count),
            sample_timer: input["timer"]
                .as_array()
                .map_or(default.sample_timer, |timer| {
                    CdTimer::from_raw(
                        timer[0].as_u64().unwrap() as i32,
                        timer[2].as_u64().unwrap() as i32,
                    )
                }),
            initialized: input["initialized"].as_bool().unwrap_or(false),
            reduced: input["reduced"].as_bool().unwrap_or(false),
            minimum: raw(input, "minimum", default.minimum),
            buffer: raw(input, "buffer", default.buffer),
        }
    }

}
