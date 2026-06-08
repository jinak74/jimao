use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

static SEEN: LazyLock<Option<Mutex<HashSet<(Kind, String)>>>> =
    LazyLock::new(|| std::env::var_os("JIMAO_TEXT_AUDIT").map(|_| Mutex::default()));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    LaidOut,
    CutOff,
}

pub(crate) fn laid_out(text: &str) {
    note(Kind::LaidOut, text);
}

pub(crate) fn cut_off(text: &str, width: u32) {
    note(Kind::CutOff, &format!("{text} (box {width} px)"));
}

fn note(kind: Kind, text: &str) {
    let Some(seen) = SEEN.as_ref() else {
        return;
    };
    let new = seen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert((kind, text.to_owned()));
    if new {
        log::info!("Text audit, {kind:?}: {text:?}");
    }
}
