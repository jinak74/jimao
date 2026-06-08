use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextState {
    pub text: String,

    pub cursor: usize,

    pub compose: Option<(usize, usize)>,
}

impl TextState {

    pub fn from_edit(text: &str, cursor: usize) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.chars().take(cursor).map(char::len_utf16).sum(),
            compose: None,
        }
    }
}

pub fn split_composition(
    units: &[u16],
    compose: Option<(usize, usize)>,
    cursor: usize,
) -> (Vec<u16>, Option<(Vec<u16>, usize)>) {
    let Some((start, end)) = compose else {
        return (units.to_vec(), None);
    };
    let start = start.min(units.len());
    let end = end.clamp(start, units.len());
    if start == end {
        return (units.to_vec(), None);
    }
    let mut committed = Vec::with_capacity(units.len() - (end - start));
    committed.extend_from_slice(&units[..start]);
    committed.extend_from_slice(&units[end..]);
    let preedit = units[start..end].to_vec();
    let caret = cursor.saturating_sub(start).min(preedit.len());
    (committed, Some((preedit, caret)))
}

pub struct Hooks {

    pub show: fn(),

    pub hide: fn(),

    pub state: fn() -> TextState,

    pub set_state: fn(&str, usize),

    pub set_secret: fn(bool),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);

static ARMED: AtomicU32 = AtomicU32::new(0);

pub fn arm(dialog: u16) {
    ARMED.store(u32::from(dialog) + 1, Ordering::Release);
}

pub fn armed(dialog: u16) -> bool {
    ARMED.load(Ordering::Acquire) == u32::from(dialog) + 1
}

pub fn clear_armed() {
    ARMED.store(0, Ordering::Release);
}

pub fn request_show() {
    SHOW_REQUESTED.store(true, Ordering::Release);
}

pub fn take_show_request() -> bool {
    SHOW_REQUESTED.swap(false, Ordering::AcqRel)
}

pub fn clear_show_request() {
    SHOW_REQUESTED.store(false, Ordering::Release);
}

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn show() {
    if let Some(hooks) = HOOKS.get() {
        (hooks.show)();
    }
}

pub fn hide() {
    if let Some(hooks) = HOOKS.get() {
        (hooks.hide)();
    }
}

pub fn state() -> TextState {
    HOOKS.get().map(|hooks| (hooks.state)()).unwrap_or_default()
}

pub fn set_state(text: &str, cursor: usize) {
    if let Some(hooks) = HOOKS.get() {
        (hooks.set_state)(text, cursor);
    }
}

pub fn set_secret(secret: bool) {
    if let Some(hooks) = HOOKS.get() {
        (hooks.set_secret)(secret);
    }
}

pub fn edit_of(old: &str, new: &str) -> (usize, String) {
    let old: Vec<char> = old.chars().collect();
    let new: Vec<char> = new.chars().collect();
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(before, after)| before == after)
        .count();
    let shared = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(shared)
        .take_while(|(before, after)| before == after)
        .count();
    let removed = old.len() - prefix - suffix;
    let inserted: String = new[prefix..new.len() - suffix].iter().collect();
    (removed, inserted)
}

pub fn resync_to(edit: &str, platform: &str) -> Option<String> {
    (edit != platform).then(|| edit.to_owned())
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::{TextState, edit_of, resync_to};

    #[test]
    fn typing_at_the_end_commits_the_added_characters() {
        assert_eq!(edit_of("", "abc"), (0, "abc".into()));
        assert_eq!(edit_of("abc", "abcd"), (0, "d".into()));
    }

    #[test]
    fn a_backspace_deletes_one_character_and_commits_nothing() {
        assert_eq!(edit_of("abcd", "abc"), (1, String::new()));
    }

    #[test]
    fn keyboard_keeps_supplementary_text_and_uses_a_utf16_caret() {
        let state = TextState::from_edit("a🙂🙂b", 3);
        assert_eq!(state.text, "a🙂🙂b");
        assert_eq!(state.cursor, 5);
    }

    #[test]
    fn a_character_the_edit_refused_makes_the_platform_follow_it() {

        let corrected = resync_to("ab", "ab안").unwrap();
        assert_eq!(corrected, "ab");
        assert_eq!(edit_of(&corrected, "ab"), (0, String::new()));
        assert_eq!(resync_to("ab", &corrected), None);
    }

    #[test]
    fn replacing_a_span_deletes_it_before_the_replacement() {
        assert_eq!(edit_of("abcd", "abXd"), (1, "X".into()));
        assert_eq!(edit_of("ab", "aXb"), (0, "X".into()));
    }
}

#[cfg(all(test, tests_util))]
mod composition_tests {
    use super::split_composition;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn no_composition_keeps_the_whole_buffer() {
        let buffer = units("hello");
        assert_eq!(split_composition(&buffer, None, 5), (buffer, None));
    }

    #[test]
    fn a_composition_is_held_back_and_its_caret_is_relative() {

        let (committed, preedit) = split_composition(&units("hini"), Some((2, 4)), 4);
        assert_eq!(String::from_utf16_lossy(&committed), "hi");
        let (text, caret) = preedit.unwrap();
        assert_eq!(String::from_utf16_lossy(&text), "ni");
        assert_eq!(caret, 2);
    }

    #[test]
    fn an_empty_composition_reads_as_none() {
        let buffer = units("hi");
        assert_eq!(split_composition(&buffer, Some((2, 2)), 2), (buffer, None));
    }
}
