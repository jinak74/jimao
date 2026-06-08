use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportEvent {

    Started,

    Progress(u64),

    Done(String),

    Failed(String),

    Cancelled,
}

static EVENTS: Mutex<VecDeque<ImportEvent>> = Mutex::new(VecDeque::new());

pub fn note(event: ImportEvent) {
    if let Ok(mut queue) = EVENTS.lock() {
        queue.push_back(event);
    }
}

#[cfg(target_os = "android")]
pub fn has_pending() -> bool {
    EVENTS.lock().is_ok_and(|queue| !queue.is_empty())
}

pub fn drain() -> Vec<ImportEvent> {
    EVENTS
        .lock()
        .map(|mut queue| queue.drain(..).collect())
        .unwrap_or_default()
}
