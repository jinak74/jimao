use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

struct Problems {
    lines: Vec<String>,
    seen: BTreeSet<String>,
}

static PROBLEMS: Mutex<Problems> = Mutex::new(Problems {
    lines: Vec::new(),
    seen: BTreeSet::new(),
});

fn problems() -> std::sync::MutexGuard<'static, Problems> {
    PROBLEMS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn report(section: &str, subject: &str, problem: &str, instead: &str) {
    let line = format!("[{section}] {subject}: {problem}; {instead}.");
    let mut problems = problems();
    if !problems.seen.contains(&line) {
        problems.seen.insert(line.clone());
        problems.lines.push(line);
    }
}

pub fn begin() {
    let mut problems = problems();
    problems.lines.clear();
    problems.seen.clear();
}

pub fn take() -> Vec<String> {
    let mut problems = problems();
    problems.seen.clear();
    std::mem::take(&mut problems.lines)
}

#[cfg(test)]
pub(crate) fn lines() -> Vec<String> {
    problems().lines.clone()
}
