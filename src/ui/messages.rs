pub const MESSAGE_SLOTS: usize = 14;

pub const MESSAGE_SLOT_CHARS: usize = 161;

pub const MESSAGE_LINE_FIT_CHARS: usize = 111;

pub const MESSAGE_WIDTH_PAD_PX: i32 = 8;

pub const MESSAGE_LINE_HEIGHT_PX: i32 = 19;

pub const MESSAGE_PREFIX_SEPARATOR: &str = ":";

pub const MESSAGE_MAX_VISIBLE_RETAIL: usize = 6;

pub(crate) const TEXT_LABEL_HIGHLIGHT_UNITS: u32 = 8;

const MESSAGE_EDIT_MAX_CHARS: usize = 0x62;

const MESSAGE_OVERFLOW_START: usize = 0x14;
const MESSAGE_OVERFLOW_END: usize = MESSAGE_EDIT_MAX_CHARS - 1;

const MESSAGE_EDIT_WIDTH_MARGIN_PX: i32 = 10;

pub(crate) const MESSAGE_X_INSET: i32 = 3;
const MESSAGE_INIT_WIDTH_INSET: i32 = 6 + 8;

const MESSAGE_SET_WIDTH_INSET: i32 = 8;

pub const NOTICE_SETTLE_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeSlot {

    Network,

    Pause,

    Replay,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct NoticeState {
    shown: Option<String>,
    wanted: Option<String>,
    wanted_since_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub text: String,
    pub rgb: [f32; 3],

    pub deadline_ms: Option<u64>,

    pub y: i32,

    reveal: Option<MessageReveal>,

    notice: Option<NoticeSlot>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct MessageReveal {
    count: u32,
    last_wall_ms: u32,
}

impl Message {

    pub fn edit_row(edit: &EditLine) -> Self {
        Self {
            text: edit.text.clone(),
            rgb: edit.rgb,
            deadline_ms: None,
            y: edit.y,
            reveal: None,
            notice: None,
        }
    }

    fn held(&self) -> bool {
        self.notice.is_some() && self.deadline_ms.is_none()
    }

    pub fn reveal_count(&self) -> u32 {
        self.reveal.map_or(0, |reveal| reveal.count)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddOutcome {

    pub added: usize,

    pub play_sound: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct MessagePost<'a> {

    pub prefix: Option<&'a str>,
    pub text: &'a str,
    pub rgb: [f32; 3],

    pub timeout_ms: Option<u64>,

    pub silent: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct MessageEdit {

    buffer: Vec<u16>,

    start: usize,
    rgb: [f32; 3],

    overflow: bool,

    hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {

    Unit(u16),

    Delete,
    Enter,
    Escape,

    RightClick,

    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditInput {

    Unchanged,

    Typed,

    Deleted,

    Ended,

    Sent(String),

    Overflowed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditLine {
    pub text: String,
    pub rgb: [f32; 3],
    pub y: i32,

    pub hidden: bool,
}

#[derive(Debug)]
pub struct MessageList {
    x: i32,
    y: i32,
    max_visible: usize,
    max_width_px: i32,

    width_inset: i32,
    messages: Vec<Message>,
    edit: Option<MessageEdit>,

    typing: bool,

    notices: [NoticeState; 3],
}

impl MessageList {
    pub fn new(x: i32, y: i32, max_visible: usize, max_width_px: i32) -> Self {
        Self {
            x,
            y,
            max_visible: max_visible.min(MESSAGE_SLOTS),
            max_width_px,
            width_inset: MESSAGE_INIT_WIDTH_INSET,
            messages: Vec::with_capacity(MESSAGE_SLOTS),
            edit: None,
            typing: true,
            notices: Default::default(),
        }
    }

    pub fn scenario() -> Self {
        Self::new(MESSAGE_X_INSET, 0, MESSAGE_MAX_VISIBLE_RETAIL, 0)
    }

    pub fn set_view(&mut self, tactical_x: i32, tactical_y: i32, tactical_w: i32) {
        let max_width_px = (tactical_w - self.width_inset).max(0);
        if max_width_px != self.max_width_px && self.edit.is_some() {
            self.end_edit();
        }
        self.x = tactical_x + MESSAGE_X_INSET;
        self.y = tactical_y;
        self.max_width_px = max_width_px;
        self.restack();
    }

    pub fn set_width(&mut self, tactical_w: i32) {
        self.width_inset = MESSAGE_SET_WIDTH_INSET;
        self.max_width_px = (tactical_w - self.width_inset).max(0);
    }

    pub fn set_typing(&mut self, typing: bool) {
        self.typing = typing;
    }

    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }

    pub fn edit_line(&self) -> Option<EditLine> {
        self.edit.as_ref().map(|edit| EditLine {
            text: String::from_utf16_lossy(&edit.buffer),
            rgb: edit.rgb,
            y: self.y,
            hidden: edit.hidden,
        })
    }

    pub fn edit_typed(&self) -> Option<&[u16]> {
        self.edit.as_ref().map(|edit| &edit.buffer[edit.start..])
    }

    pub fn hide_edit(&mut self) {
        if let Some(edit) = self.edit.as_mut() {
            edit.hidden = true;
        }
    }

    pub fn lane_box(&self) -> (i32, i32, i32, i32) {
        (
            self.x,
            self.y,
            self.max_width_px,
            self.max_visible as i32 * MESSAGE_LINE_HEIGHT_PX,
        )
    }

    pub fn edit_ime_state(&self) -> Option<(String, usize)> {
        self.edit.as_ref().map(|edit| {
            let typed = edit.buffer.get(edit.start..).unwrap_or(&[]);
            let text = String::from_utf16_lossy(typed);
            let caret = text.chars().count();
            (text, caret)
        })
    }

    pub fn add_edit(&mut self, prefix: &str, rgb: [f32; 3], overflow: bool) -> bool {
        if self.edit.is_some() {
            return false;
        }
        if self.max_visible < self.messages.len() + 1 && !self.messages.is_empty() {
            self.evict_oldest();
        }
        let buffer: Vec<u16> = prefix.encode_utf16().collect();
        self.edit = Some(MessageEdit {
            start: buffer.len(),
            buffer,
            rgb,
            overflow,
            hidden: false,
        });
        self.restack();
        self.max_visible = self.max_visible.saturating_sub(1);
        true
    }

    pub fn input(&mut self, key: EditKey, measure: &dyn Fn(&str) -> i32) -> EditInput {
        let limit = self.max_width_px - MESSAGE_EDIT_WIDTH_MARGIN_PX;
        let Some(edit) = self.edit.as_mut() else {
            return EditInput::Unchanged;
        };
        match key {
            EditKey::RightClick | EditKey::Escape => {
                self.end_edit();
                EditInput::Ended
            }
            EditKey::Delete => {
                if edit.buffer.len() > edit.start {
                    edit.buffer.pop();
                    EditInput::Deleted
                } else {
                    EditInput::Unchanged
                }
            }
            EditKey::Enter => {
                let typed = edit.buffer.len() - edit.start;
                if typed == 0 {
                    self.end_edit();
                    return EditInput::Ended;
                }
                if typed < MESSAGE_EDIT_MAX_CHARS - 1 {
                    edit.buffer.push(u16::from(b' '));
                }

                let text = String::from_utf16_lossy(&edit.buffer[edit.start..]);
                self.end_edit();
                EditInput::Sent(text)
            }
            EditKey::Unit(unit) if unit >= 0x20 => {
                if edit.buffer.len() - edit.start < MESSAGE_EDIT_MAX_CHARS - 1 {
                    edit.buffer.push(unit);
                    if measure(&String::from_utf16_lossy(&edit.buffer)) < limit {
                        return EditInput::Typed;
                    }
                    edit.buffer.pop();
                }
                if !edit.overflow {
                    return EditInput::Unchanged;
                }
                let typed = &edit.buffer[edit.start..];
                let cut = trim_message_cut(typed, MESSAGE_OVERFLOW_START, MESSAGE_OVERFLOW_END);
                let chunk = String::from_utf16_lossy(&typed[..cut]);
                edit.buffer.drain(edit.start..edit.start + cut);
                edit.buffer.push(unit);
                EditInput::Overflowed(chunk)
            }
            EditKey::Unit(_) | EditKey::Other => EditInput::Unchanged,
        }
    }

    fn end_edit(&mut self) {
        if self.edit.take().is_some() {
            self.restack();
            self.max_visible += 1;
        }
    }

    pub fn x(&self) -> i32 {
        self.x
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn add_message(
        &mut self,
        post: &MessagePost,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
    ) -> AddOutcome {
        let mut outcome = AddOutcome {
            added: 0,
            play_sound: false,
        };
        self.add_inner(
            post,
            post.text,
            post.silent,
            None,
            now_ms,
            measure,
            &mut outcome,
        );
        outcome
    }

    pub fn show_notice(
        &mut self,
        slot: NoticeSlot,
        post: Option<&MessagePost>,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
    ) {
        let notice = &mut self.notices[slot as usize];
        let wanted = post.map(|post| post.text);
        if notice.wanted.as_deref() != wanted {
            notice.wanted = wanted.map(str::to_owned);
            notice.wanted_since_ms = now_ms;
        }
        if notice.shown.as_deref() == wanted
            || now_ms.saturating_sub(notice.wanted_since_ms) < NOTICE_SETTLE_MS
        {
            return;
        }
        notice.shown = notice.wanted.clone();
        self.messages.retain(|message| message.notice != Some(slot));
        self.restack();
        if let Some(post) = post {
            let mut outcome = AddOutcome {
                added: 0,
                play_sound: false,
            };
            self.add_inner(
                post,
                post.text,
                post.silent,
                Some(slot),
                now_ms,
                measure,
                &mut outcome,
            );
        }
    }

    fn evict_oldest(&mut self) {
        let oldest = self
            .messages
            .iter()
            .position(|message| !message.held())
            .unwrap_or(0);
        self.messages.remove(oldest);
    }

    fn add_inner(
        &mut self,
        post: &MessagePost,
        text: &str,
        silent: bool,
        notice: Option<NoticeSlot>,
        now_ms: u64,
        measure: &dyn Fn(&str) -> i32,
        outcome: &mut AddOutcome,
    ) {
        if text.is_empty() {
            return;
        }

        let compose_prefix = match post.prefix {
            Some(p) => format!("{p}{MESSAGE_PREFIX_SEPARATOR}"),
            None => String::new(),
        };

        let budget = self.max_width_px - measure(&compose_prefix) - MESSAGE_WIDTH_PAD_PX;
        if budget <= 0 {
            return;
        }

        let fit_bytes = count_fitting_units(text, budget, MESSAGE_LINE_FIT_CHARS, measure);
        if fit_bytes == 0 {
            return;
        }
        let mut line = compose_prefix;
        line.push_str(&text[..fit_bytes]);
        let line: String = line.chars().take(MESSAGE_SLOT_CHARS).collect();

        if self.max_visible > 0
            && self.max_visible < self.messages.len() + usize::from(self.edit.is_some()) + 1
            && !self.messages.is_empty()
        {
            self.evict_oldest();
        }

        if self.messages.len() >= MESSAGE_SLOTS {
            return;
        }

        self.messages.push(Message {
            text: line,
            rgb: post.rgb,
            deadline_ms: post.timeout_ms.map(|t| now_ms + t),
            y: 0,
            reveal: (!silent && self.typing).then(MessageReveal::default),
            notice,
        });
        self.restack();
        outcome.added += 1;
        if !silent {
            outcome.play_sound = true;
        }

        if fit_bytes < text.len() {
            let remainder = text[fit_bytes..].trim_start_matches(|c: char| (c as u32) < 0x20);
            if !remainder.is_empty() {
                self.add_inner(post, remainder, true, notice, now_ms, measure, outcome);
            }
        }
    }

    pub fn manage(&mut self, now_ms: u64) -> bool {
        let before = self.messages.len();
        self.messages
            .retain(|m| m.deadline_ms.is_none_or(|d| now_ms <= d));
        let expired = self.messages.len() != before;
        if expired {
            self.restack();
        }
        expired
    }

    pub fn advance_reveal(&mut self, wall_ms: u32) -> usize {
        let mut sound_requests = 0;
        for message in &mut self.messages {
            let Some(reveal) = &mut message.reveal else {
                continue;
            };
            let previous = reveal.count;
            reveal.count = if previous == 0 {
                1
            } else {
                previous.wrapping_add(wall_ms.wrapping_sub(reveal.last_wall_ms) >> 4)
            };
            if previous != reveal.count {
                reveal.last_wall_ms = wall_ms;
            }
            if (reveal.count as i32) <= message.text.encode_utf16().count() as i32 {
                sound_requests += 1;
            }
        }
        sound_requests
    }

    pub fn revealing(&self) -> bool {
        self.messages.iter().any(|message| {
            message.reveal.is_some_and(|reveal| {
                reveal.count == 0
                    || u64::from(reveal.count)
                        < message.text.encode_utf16().count() as u64
                            + u64::from(TEXT_LABEL_HIGHLIGHT_UNITS)
            })
        })
    }

    fn restack(&mut self) {
        let base = self.y
            + if self.edit.is_some() {
                MESSAGE_LINE_HEIGHT_PX
            } else {
                0
            };
        for (i, m) in self.messages.iter_mut().enumerate() {
            m.y = base + i as i32 * MESSAGE_LINE_HEIGHT_PX;
        }
    }
}

fn trim_message_cut(text: &[u16], min: usize, max: usize) -> usize {
    let max = max.min(text.len());
    (min..=max)
        .rev()
        .find(|&cut| cut > 0 && text[cut - 1] < 0x21)
        .unwrap_or(min)
        .min(text.len())
}

fn count_fitting_units(
    text: &str,
    budget_px: i32,
    max_units: usize,
    measure: &dyn Fn(&str) -> i32,
) -> usize {
    let mut units = 0usize;
    let mut fitted = 0usize;
    for (idx, ch) in text.char_indices() {
        let end = idx + ch.len_utf8();
        if measure(&text[..end]) > budget_px {
            if u32::from(ch) > 0x20
                && fitted != 0
                && let Some(brk) = text[..idx].rfind(|c: char| u32::from(c) <= 0x20)
            {
                return brk + 1;
            }
            return fitted;
        }
        fitted = end;
        units += ch.len_utf16();
        if units >= max_units || ch == '\r' || ch == '\n' {
            return fitted;
        }
    }
    fitted
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn mono(s: &str) -> i32 {
        s.chars().count() as i32 * 10
    }

    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

    fn list(max_visible: usize, width: i32) -> MessageList {
        MessageList::new(3, 0, max_visible, width)
    }

    fn post<'a>(
        prefix: Option<&'a str>,
        text: &'a str,
        timeout_ms: Option<u64>,
        silent: bool,
    ) -> MessagePost<'a> {
        MessagePost {
            prefix,
            text,
            rgb: WHITE,
            timeout_ms,
            silent,
        }
    }

    #[test]
    fn add_composes_prefix_and_restacks_19px() {
        let mut l = list(6, 500);
        let o = l.add_message(&post(Some("Boris"), "attack", None, false), 0, &mono);
        assert_eq!(o.added, 1);
        assert!(o.play_sound);
        let o = l.add_message(&post(None, "second", None, true), 0, &mono);
        assert!(!o.play_sound, "silent add suppresses the sound");
        let rows = l.messages();
        assert_eq!(rows[0].text, "Boris:attack");
        assert_eq!(rows[1].text, "second");
        assert_eq!(rows[0].y, 0);
        assert_eq!(rows[1].y, MESSAGE_LINE_HEIGHT_PX, "19 px stride");
    }

    #[test]
    fn eviction_drops_oldest_at_cap() {
        let mut l = list(3, 500);
        for i in 0..4 {
            l.add_message(&post(None, &format!("m{i}"), None, true), 0, &mono);
        }
        let texts: Vec<&str> = l.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["m1", "m2", "m3"], "head (oldest) evicted");
        assert_eq!(l.messages()[0].y, 0, "restacked from the top");
    }

    #[test]
    fn wrap_recursion_reincludes_prefix_and_is_silent() {

        let mut l = list(6, 200);
        let text = "aaaa bbbb cccc dddd eeee";
        let o = l.add_message(&post(Some("P"), text, None, false), 0, &mono);
        assert!(o.added >= 2, "wrapped into multiple rows");
        assert!(o.play_sound, "ONE sound for the top-level add");
        for row in l.messages() {
            assert!(
                row.text.starts_with("P:"),
                "prefix re-included on wraps: {}",
                row.text
            );
            assert!(mono(&row.text) <= 200 - MESSAGE_WIDTH_PAD_PX + 20);
        }
        assert_eq!(
            l.advance_reveal(100),
            1,
            "only the nonsilent first row types"
        );
        assert_eq!(l.messages()[0].reveal_count(), 1);
        assert!(l.messages()[1..].iter().all(|row| row.reveal_count() == 0));

        let joined: String = l
            .messages()
            .iter()
            .map(|m| m.text.trim_start_matches("P:"))
            .collect::<Vec<_>>()
            .join(" ");
        let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(normalize(&joined), normalize(text));
    }

    #[test]
    fn word_break_backs_up_to_last_space() {

        let fit = count_fitting_units("hello worlds", 100, 111, &mono);
        assert_eq!(&"hello worlds"[..fit], "hello ");
    }

    fn row_texts(l: &MessageList) -> Vec<&str> {
        l.messages().iter().map(|m| m.text.as_str()).collect()
    }

    #[test]
    fn an_overflowing_space_cuts_before_itself() {

        let mut l = list(6, 108);
        l.add_message(&post(None, "abcd fghij klm", None, true), 0, &mono);
        assert_eq!(row_texts(&l), ["abcd fghij", " klm"]);
    }

    #[test]
    fn the_unit_cap_and_a_newline_cut_without_backing_up() {
        let mut l = list(14, 100_000);
        l.add_message(&post(None, &"abcd ".repeat(30), None, true), 0, &mono);
        assert_eq!(l.messages()[0].text.encode_utf16().count(), 111);
        assert!(l.messages()[0].text.ends_with('a'));
        let mut l = list(6, 100_000);
        l.add_message(&post(None, "ab\ncd", None, true), 0, &mono);
        assert_eq!(row_texts(&l), ["ab\n", "cd"]);
    }

    #[test]
    fn set_width_widens_the_wrap_by_six_pixels() {
        let text = "a".repeat(18);
        let mut l = MessageList::scenario();
        l.set_view(0, 0, 200);
        assert_eq!(l.x(), 3);
        l.add_message(&post(None, &text, None, true), 0, &mono);
        assert_eq!(l.messages().len(), 2, "186 − 8 px holds 17 units");
        let mut l = MessageList::scenario();
        l.set_view(0, 0, 200);
        l.set_width(200);
        l.set_view(0, 0, 200);
        l.add_message(&post(None, &text, None, true), 0, &mono);
        assert_eq!(row_texts(&l), [text.as_str()], "192 − 8 px holds 18");
    }

    #[test]
    fn zero_budget_or_unfittable_adds_nothing() {
        let mut l = list(6, 5);
        let o = l.add_message(&post(None, "text", None, false), 0, &mono);
        assert_eq!(o.added, 0);
        assert!(!o.play_sound);

        let mut l2 = list(6, 17);
        let o = l2.add_message(&post(None, "x", None, false), 0, &mono);
        assert_eq!(o.added, 0);
    }

    #[test]
    fn manage_expires_strictly_after_deadline() {
        let mut l = list(6, 500);
        l.add_message(&post(None, "temp", Some(1000), true), 0, &mono);
        l.add_message(&post(None, "forever", None, true), 0, &mono);
        assert!(!l.manage(1000), "now == deadline: kept (strict >)");
        assert!(l.manage(1001), "now > deadline: expired");
        let texts: Vec<&str> = l.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["forever"], "0/None = never expires");
        assert_eq!(l.messages()[0].y, 0, "restacked after expiry");
    }

    #[test]
    fn first_poll_after_a_pause_expires_elapsed_deadlines() {
        let mut l = list(6, 500);
        l.add_message(&post(None, "temp", Some(4_000), true), 0, &mono);
        assert!(!l.manage(1_000));

        assert_eq!(l.messages().len(), 1);
        assert!(l.manage(11_000));
        assert!(l.messages().is_empty());
    }

    #[test]
    fn typing_counts_utf16_paints_and_raw_wall_time_independently_of_expiry() {
        let mut l = list(6, 500);

        l.add_message(&post(None, "A😀 B", Some(1_000), false), 0, &mono);
        assert_eq!(l.advance_reveal(100), 1);
        assert_eq!(l.messages()[0].reveal_count(), 1);
        assert_eq!(l.advance_reveal(115), 1, "requests every successful paint");
        assert_eq!(l.messages()[0].reveal_count(), 1);
        assert_eq!(l.advance_reveal(131), 1);
        assert_eq!(l.messages()[0].reveal_count(), 2);
        assert_eq!(l.advance_reveal(147), 1, "31ms remainder was discarded");
        assert_eq!(l.messages()[0].reveal_count(), 3);
        assert_eq!(
            l.advance_reveal(179),
            1,
            "count == UTF16 length still types"
        );
        assert_eq!(l.messages()[0].reveal_count(), 5);

        assert_eq!(l.messages().len(), 1);
        assert_eq!(l.advance_reveal(10_000), 0, "typing uses raw wall time");
        assert!(l.messages()[0].reveal_count() > 5 + 8);
        assert!(l.manage(11_000));
        assert_eq!(l.advance_reveal(11_001), 0, "expired labels own no state");
    }

    #[test]
    fn a_reveal_settles_once_the_highlight_passes_the_text() {
        let mut l = list(6, 500);
        l.add_message(&post(None, "Hi", Some(100_000), false), 0, &mono);
        let colours = |l: &MessageList| {
            let reveal = crate::render::bit_font::text_label_reveal(
                l.messages()[0].reveal_count(),
                [200, 40, 40],
            );
            (1..=2)
                .map(|unit| crate::render::shell_text_reveal::encoded_unit_rgb(unit, reveal))
                .collect::<Vec<_>>()
        };
        assert!(l.revealing(), "the first paint starts the reveal");
        let mut wall = 100;
        l.advance_reveal(wall);
        while l.revealing() {
            let before = colours(&l);
            wall += 16;
            l.advance_reveal(wall);
            assert_ne!(
                colours(&l),
                before,
                "count {}",
                l.messages()[0].reveal_count()
            );
        }
        assert_eq!(l.messages()[0].reveal_count(), 2 + 8);
        let settled = colours(&l);
        for _ in 0..3 {
            wall += 16;
            assert_eq!(l.advance_reveal(wall), 0);
            assert_eq!(colours(&l), settled);
        }
    }

    #[test]
    fn typing_clock_wraps_like_time_get_time_and_eviction_resets_new_rows() {
        let mut l = list(1, 500);
        l.add_message(&post(None, "abc", None, false), 0, &mono);
        assert_eq!(l.advance_reveal(u32::MAX - 7), 1);
        assert_eq!(l.advance_reveal(8), 1);
        assert_eq!(l.messages()[0].reveal_count(), 2);
        l.add_message(&post(None, "new", None, false), 0, &mono);
        assert_eq!(l.advance_reveal(100_000), 1);
        assert_eq!(l.messages()[0].reveal_count(), 1);
    }

    fn typed(list: &mut MessageList, text: &str) -> Vec<EditInput> {
        text.encode_utf16()
            .map(|unit| list.input(EditKey::Unit(unit), &mono))
            .collect()
    }

    #[test]
    fn edit_takes_the_top_row_and_one_slot_until_it_ends() {
        let mut l = list(6, 500);
        for i in 0..6 {
            l.add_message(&post(None, &format!("m{i}"), None, true), 0, &mono);
        }
        assert!(l.add_edit("From A:", WHITE, true));
        assert!(!l.add_edit("From A:", WHITE, true), "refused while editing");
        let texts: Vec<&str> = l.messages().iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["m1", "m2", "m3", "m4", "m5"], "AddEdit evicts one");
        assert_eq!(l.messages()[0].y, MESSAGE_LINE_HEIGHT_PX, "rows move down");
        assert_eq!(l.edit_line().unwrap().y, 0);

        l.add_message(&post(None, "n", None, true), 0, &mono);
        assert_eq!(l.messages().len(), 5);
        assert_eq!(l.messages()[4].y, 5 * MESSAGE_LINE_HEIGHT_PX);
        assert_eq!(l.input(EditKey::RightClick, &mono), EditInput::Ended);
        assert!(!l.editing());
        assert_eq!(l.messages()[0].y, 0, "rows move back up");
        l.add_message(&post(None, "o", None, true), 0, &mono);
        assert_eq!(l.messages().len(), 6, "cap restored");
    }

    #[test]
    fn edit_is_append_only_and_backspace_stops_at_the_prefix() {
        let mut l = list(6, 500);
        assert_eq!(l.input(EditKey::Unit(0x41), &mono), EditInput::Unchanged);
        l.add_edit("From A:", WHITE, true);
        assert_eq!(typed(&mut l, "hi"), [EditInput::Typed, EditInput::Typed]);
        assert_eq!(l.input(EditKey::Unit(0x09), &mono), EditInput::Unchanged);
        assert_eq!(l.input(EditKey::Other, &mono), EditInput::Unchanged);
        assert_eq!(l.edit_line().unwrap().text, "From A:hi");
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Deleted);
        assert_eq!(l.input(EditKey::Delete, &mono), EditInput::Unchanged);
        assert_eq!(l.edit_line().unwrap().text, "From A:");
        assert_eq!(l.input(EditKey::Enter, &mono), EditInput::Ended, "empty");
        l.add_edit("From A:", WHITE, true);
        typed(&mut l, "go");
        assert_eq!(
            l.input(EditKey::Enter, &mono),
            EditInput::Sent("go ".into()),
            "Enter appends one space"
        );
        l.add_edit("P:", WHITE, true);
        assert_eq!(l.input(EditKey::Escape, &mono), EditInput::Ended);
    }

    #[test]
    fn a_full_line_is_split_at_the_last_space_after_unit_20() {

        let mut l = list(6, 100_000);
        l.add_edit("P:", WHITE, true);
        let text = format!("{} {}", "a".repeat(30), "b".repeat(66));
        assert!(typed(&mut l, &text).iter().all(|r| *r == EditInput::Typed));
        assert_eq!(
            l.input(EditKey::Unit(u16::from(b'c')), &mono),
            EditInput::Overflowed(format!("{} ", "a".repeat(30))),
            "the cut includes the space"
        );
        assert_eq!(
            l.edit_line().unwrap().text,
            format!("P:{}c", "b".repeat(66))
        );

        let mut l = list(6, 100_000);
        l.add_edit("P:", WHITE, true);
        typed(&mut l, &"x".repeat(97));
        assert_eq!(
            l.input(EditKey::Unit(u16::from(b'y')), &mono),
            EditInput::Overflowed("x".repeat(20))
        );

        let mut l = list(6, 100_000);
        l.add_edit("P:", WHITE, false);
        typed(&mut l, &"x".repeat(97));
        assert_eq!(l.input(EditKey::Unit(0x79), &mono), EditInput::Unchanged);
    }

    #[test]
    fn the_whole_edit_line_must_stay_10_px_inside_the_width() {

        let mut l = list(6, 200);
        l.add_edit("P:", WHITE, false);
        assert!(
            typed(&mut l, &"x".repeat(16))
                .iter()
                .all(|r| *r == EditInput::Typed)
        );
        assert_eq!(l.input(EditKey::Unit(0x78), &mono), EditInput::Unchanged);
        assert_eq!(
            l.input(EditKey::Enter, &mono),
            EditInput::Sent(format!("{} ", "x".repeat(16)))
        );
    }

    #[test]
    fn a_width_change_drops_the_edit() {
        let mut l = list(6, 500);
        l.add_edit("P:", WHITE, true);
        l.set_view(0, 0, 514);
        assert!(l.editing());
        l.set_view(0, 0, 614);
        assert!(!l.editing());
    }

    #[test]
    fn a_closed_scroll_text_gate_adds_whole_rows() {
        let mut l = list(6, 500);
        l.set_typing(false);
        let o = l.add_message(&post(None, "abc", None, false), 0, &mono);
        assert!(o.play_sound, "the sound does not depend on the gate");
        assert_eq!(l.advance_reveal(100), 0);
        assert_eq!(l.messages()[0].reveal_count(), 0, "drawn whole");
    }

    #[test]
    fn line_char_cap_111_applies() {
        let mut l = list(14, 100_000);
        let long = "y".repeat(300);
        let o = l.add_message(&post(None, &long, None, true), 0, &mono);
        assert!(o.added >= 2);
        assert_eq!(
            l.messages()[0].text.chars().count(),
            MESSAGE_LINE_FIT_CHARS,
            "first row capped at 111 chars"
        );
    }

    fn want(
        l: &mut MessageList,
        slot: NoticeSlot,
        text: Option<&str>,
        timeout: Option<u64>,
        now: u64,
    ) {
        let notice = text.map(|text| post(None, text, timeout, true));
        l.show_notice(slot, notice.as_ref(), now, &mono);
    }

    const SETTLE: u64 = NOTICE_SETTLE_MS;

    #[test]
    fn a_status_notice_stays_while_its_state_lasts() {
        let mut l = list(3, 500);
        want(&mut l, NoticeSlot::Network, Some("Reconnecting"), None, 0);
        assert!(l.messages().is_empty(), "not yet a settle time");
        want(
            &mut l,
            NoticeSlot::Network,
            Some("Reconnecting"),
            None,
            SETTLE,
        );
        for i in 0..3 {
            l.add_message(&post(None, &format!("m{i}"), Some(10), true), SETTLE, &mono);
        }
        assert_eq!(row_texts(&l), ["Reconnecting", "m1", "m2"]);
        l.manage(u64::MAX);
        assert_eq!(row_texts(&l), ["Reconnecting"]);
        want(&mut l, NoticeSlot::Network, None, None, 5 * SETTLE);
        assert_eq!(row_texts(&l), ["Reconnecting"]);
        want(&mut l, NoticeSlot::Network, None, None, 6 * SETTLE);
        assert!(l.messages().is_empty());
    }

    #[test]
    fn a_status_notice_ignores_shorter_changes() {
        let mut l = list(6, 500);
        let behind = Some("Catching up");
        want(&mut l, NoticeSlot::Network, behind, None, 0);
        want(&mut l, NoticeSlot::Network, behind, None, SETTLE - 1);
        assert!(l.messages().is_empty(), "a blip adds no row");
        for (text, now) in [
            (None, SETTLE - 1),
            (behind, 3 * SETTLE),
            (behind, 4 * SETTLE),
        ] {
            want(&mut l, NoticeSlot::Network, text, None, now);
        }
        l.add_message(&post(None, "m", Some(10 * SETTLE), true), 4 * SETTLE, &mono);
        for (text, now) in [
            (None, 4 * SETTLE + 1),
            (behind, 5 * SETTLE - 1),
            (behind, 6 * SETTLE),
        ] {
            want(&mut l, NoticeSlot::Network, text, None, now);
        }
        assert_eq!(row_texts(&l), ["Catching up", "m"], "a dip keeps the row");
    }

    #[test]
    fn a_timed_status_notice_expires_once() {
        let mut l = list(6, 500);
        want(&mut l, NoticeSlot::Replay, Some("Replay"), Some(100), 0);
        want(
            &mut l,
            NoticeSlot::Replay,
            Some("Replay"),
            Some(100),
            SETTLE,
        );
        assert_eq!(row_texts(&l), ["Replay"]);
        l.manage(SETTLE + 101);
        want(
            &mut l,
            NoticeSlot::Replay,
            Some("Replay"),
            Some(100),
            5 * SETTLE,
        );
        assert!(l.messages().is_empty(), "an expired notice stays gone");
        want(
            &mut l,
            NoticeSlot::Replay,
            Some("Replay ended"),
            None,
            5 * SETTLE,
        );
        want(
            &mut l,
            NoticeSlot::Replay,
            Some("Replay ended"),
            None,
            6 * SETTLE,
        );
        assert_eq!(row_texts(&l), ["Replay ended"]);
    }
}
