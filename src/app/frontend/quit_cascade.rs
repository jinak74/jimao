use crate::util::time::Instant;

const WAIT_CEILING_MS: u64 = 0xBB8 * 16;

#[derive(Debug, Clone)]
pub(crate) struct QuitCascade {
    started_at: Instant,
}

impl QuitCascade {

    pub(crate) fn start(now: Instant) -> Self {
        Self { started_at: now }
    }

    pub(crate) fn finished(&self, now: Instant, waiting: bool) -> bool {
        let elapsed_ms = now.duration_since(self.started_at).as_millis() as u64;
        !waiting || elapsed_ms >= WAIT_CEILING_MS
    }
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_wait_ends_when_either_side_stops_or_at_the_ceiling() {
        let t0 = Instant::now();
        let cascade = QuitCascade::start(t0);
        assert!(!cascade.finished(t0 + Duration::from_millis(900), true));
        assert!(cascade.finished(t0 + Duration::from_millis(1_000), false));
        assert!(cascade.finished(t0 + Duration::from_millis(WAIT_CEILING_MS), true));
    }
}
