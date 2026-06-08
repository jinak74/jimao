pub use web_time::{Duration, Instant};

pub fn blink_phase(start_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(start_ms) / 1000 % 2 == 1
}
