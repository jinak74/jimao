use crate::ui::jol_account::NAME_LIMIT;
use crate::ui::jol_options::JolPreferences;
use crate::util::native_string::wcs_starts_with_ignore_case;

#[derive(Debug, Clone, Default)]
pub(crate) struct JolChatCommands {

    pub(crate) page: Vec<u16>,

    pub(crate) reply: Vec<u16>,

    pub(crate) reply_short: Vec<u16>,

    pub(crate) online: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JolChatLine {

    Say(Vec<u16>),

    Page { name: Vec<u16>, text: Vec<u16> },

    Reply { text: Vec<u16> },

    Locate { name: Vec<u16> },

    Notice(&'static str),
}

const SPACE: u16 = b' ' as u16;

fn skip_spaces(rest: &[u16]) -> &[u16] {
    let start = rest
        .iter()
        .position(|unit| *unit != SPACE)
        .unwrap_or(rest.len());
    &rest[start..]
}

fn take_word(rest: &[u16], limit: usize) -> (&[u16], &[u16]) {
    let length = rest
        .iter()
        .take(limit)
        .position(|unit| *unit == SPACE)
        .unwrap_or(rest.len().min(limit));
    rest.split_at(length)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct JolChatFilterCommands {

    pub(crate) buddy: Vec<u16>,

    pub(crate) clan: Vec<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JolChatFilter {
    Buddy,
    Clan,
}

impl JolChatFilter {

    pub(crate) fn notice(self, on: bool) -> &'static str {
        match (self, on) {
            (Self::Buddy, true) => "TXT_BUDDY_FILTER_ON",
            (Self::Buddy, false) => "TXT_BUDDY_FITER_OFF",
            (Self::Clan, true) => "TXT_CLAN_FILTER_ON",
            (Self::Clan, false) => "TXT_CLAN_FILTER_OFF",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JolLobbyChatLine {
    Line(JolChatLine),
    Filter(JolChatFilter),
}

pub(crate) fn parse_lobby(
    line: &[u16],
    commands: &JolChatCommands,
    filters: &JolChatFilterCommands,
    last_pager_known: bool,
) -> JolLobbyChatLine {
    if let Some(parsed) = parse_page_or_reply(line, commands, last_pager_known) {
        return JolLobbyChatLine::Line(parsed);
    }
    for (word, filter) in [
        (&filters.buddy, JolChatFilter::Buddy),
        (&filters.clan, JolChatFilter::Clan),
    ] {
        if !word.is_empty() && wcs_starts_with_ignore_case(line, word) {
            return JolLobbyChatLine::Filter(filter);
        }
    }
    JolLobbyChatLine::Line(parse_locate_or_say(line, commands))
}

pub(crate) fn parse(
    line: &[u16],
    commands: &JolChatCommands,
    last_pager_known: bool,
) -> JolChatLine {
    parse_page_or_reply(line, commands, last_pager_known)
        .unwrap_or_else(|| parse_locate_or_say(line, commands))
}

fn parse_page_or_reply(
    line: &[u16],
    commands: &JolChatCommands,
    last_pager_known: bool,
) -> Option<JolChatLine> {
    if !commands.page.is_empty() && wcs_starts_with_ignore_case(line, &commands.page) {
        let rest = skip_spaces(&line[commands.page.len()..]);

        let (name, rest) = take_word(rest, NAME_LIMIT + 1);
        let text = skip_spaces(rest);
        return Some(if name.is_empty() {
            JolChatLine::Notice("TXT_NO_NAME_SPECIFIED")
        } else if name.len() > NAME_LIMIT {
            JolChatLine::Notice("TXT_NAME_TOO_LONG")
        } else if text.is_empty() {
            JolChatLine::Notice("TXT_CANT_SEND_BLANK_PAGE")
        } else {
            JolChatLine::Page {
                name: name.to_vec(),
                text: text.to_vec(),
            }
        });
    }
    let reply_long =
        !commands.reply.is_empty() && wcs_starts_with_ignore_case(line, &commands.reply);
    let reply_short = !commands.reply_short.is_empty() && line.starts_with(&commands.reply_short);
    if reply_long || reply_short {

        let prefix = if line.starts_with(&commands.reply) {
            commands.reply.len()
        } else {
            commands.reply_short.len()
        };
        let text = skip_spaces(line.get(prefix..).unwrap_or_default());
        return Some(if !last_pager_known {
            JolChatLine::Notice("TXT_NO_ONE_WHOM_TO_REPLY")
        } else if text.is_empty() {
            JolChatLine::Notice("TXT_CANT_SEND_BLANK_PAGE")
        } else {
            JolChatLine::Reply {
                text: text.to_vec(),
            }
        });
    }
    None
}

fn parse_locate_or_say(line: &[u16], commands: &JolChatCommands) -> JolChatLine {
    if !commands.online.is_empty() && line.starts_with(&commands.online) {
        let rest = skip_spaces(&line[commands.online.len()..]);

        let (name, _) = take_word(rest, NAME_LIMIT);
        return if name.is_empty() {
            JolChatLine::Notice("TXT_NO_NAME")
        } else {
            JolChatLine::Locate {
                name: name.to_vec(),
            }
        };
    }
    JolChatLine::Say(line.to_vec())
}

pub(crate) fn trim_line_end(text: &[u16]) -> &[u16] {
    let end = text
        .iter()
        .rposition(|unit| !matches!(*unit, 0x0A | 0x0D))
        .map_or(0, |index| index + 1);
    &text[..end]
}

pub(crate) const SAY_COLOR: u32 = 0x40FFFF;
pub(crate) const PRIVATE_COLOR: u32 = 0xFF8080;
pub(crate) const EMOTE_COLOR: u32 = 0x3050FF;
pub(crate) const PRIVATE_EMOTE_COLOR: u32 = 0xFF00FF;

pub(crate) fn say_echo(nickname: &str, text: &[u16]) -> Vec<u16> {
    let mut line: Vec<u16> = format!("[{nickname}] ").encode_utf16().collect();
    line.extend_from_slice(text);
    line
}

pub(crate) fn page_echo(nickname: &str, target: &[u16], text: &[u16]) -> Vec<u16> {
    let mut line: Vec<u16> = format!("[{nickname} > ").encode_utf16().collect();
    line.extend_from_slice(target);
    line.extend("] ".encode_utf16());
    line.extend_from_slice(text);
    line
}

pub(crate) fn emote_echo(nickname: &str, text: &[u16]) -> Vec<u16> {
    let mut line: Vec<u16> = format!("{nickname} ").encode_utf16().collect();
    line.extend_from_slice(text);
    line
}

pub(crate) const PUBLIC_COLOR: u32 = 0xF0F0;
pub(crate) const OPERATOR_COLOR: u32 = 0xFFFF00;

pub(crate) const PAGE_COLOR: u32 = 0xFF_FFFF;

pub(crate) const WARNING_COLOR: u32 = 0x40_40FF;

pub(crate) struct JolSender<'a> {
    pub(crate) operator: bool,
    pub(crate) name: &'a str,
    pub(crate) clan: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JolDisplayFilters {

    pub(crate) latin: bool,
    pub(crate) asian: bool,

    pub(crate) buddies: bool,
    pub(crate) clan: bool,
}

impl JolDisplayFilters {

    pub(crate) fn new(preferences: &JolPreferences, modern: bool) -> Self {
        Self {
            latin: preferences.display_latin != 0 || modern,
            asian: preferences.display_asian != 0 || modern,
            buddies: preferences.display_buddies && !modern,
            clan: preferences.display_clan && !modern,
        }
    }
}

pub(crate) fn language_gate(
    sender: &JolSender,
    setup_open: bool,
    text: &[u16],
    filters: JolDisplayFilters,
) -> bool {
    if sender.operator || setup_open {
        return true;
    }
    if text.iter().all(|unit| *unit < 0x100) {
        filters.latin
    } else {
        filters.asian
    }
}

pub(crate) fn buddy_clan_gate(
    sender: &JolSender,
    local_clan: Option<&str>,
    buddies: &[String],
    filters: JolDisplayFilters,
    lobby_open: bool,
) -> bool {
    if !(filters.buddies || filters.clan) || !lobby_open {
        return true;
    }
    let Some(local_clan) = local_clan else {
        return true;
    };
    let clan_match = sender.clan.eq_ignore_ascii_case(local_clan);
    let buddy_match = buddies.iter().any(|buddy| buddy == sender.name);
    match (filters.buddies, filters.clan) {
        (true, true) => clan_match || buddy_match,
        (true, false) => buddy_match,
        _ => clan_match,
    }
}

pub(crate) fn received_line(
    sender: &JolSender,
    text: &[u16],
    private: bool,
    action: bool,
) -> (Vec<u16>, u32) {
    let (prefix, color) = match (action, private) {
        (true, false) => (format!("{} ", sender.name), EMOTE_COLOR),
        (true, true) => (format!("{} ", sender.name), PRIVATE_EMOTE_COLOR),
        (false, false) => (
            format!("[{}] : ", sender.name),
            if sender.operator {
                OPERATOR_COLOR
            } else {
                PUBLIC_COLOR
            },
        ),
        (false, true) => (
            format!("{} : ", sender.name),
            if sender.operator {
                OPERATOR_COLOR
            } else {
                PRIVATE_COLOR
            },
        ),
    };
    let mut line: Vec<u16> = prefix.encode_utf16().collect();
    line.extend_from_slice(text);
    (line, color)
}

pub(crate) fn timed_line(text: Vec<u16>, sent_at: Option<u64>, now: u64) -> Vec<u16> {
    if text.iter().all(|unit| matches!(unit, 0 | 9 | 10 | 13 | 32)) {
        return text;
    }
    let Some((hour, minute)) =
        crate::util::native_file_time::local_hour_minute(sent_at.unwrap_or(now))
    else {
        return text;
    };
    let mut line: Vec<u16> = format!("{hour:02}:{minute:02} ").encode_utf16().collect();
    line.extend(text);
    line
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn lobby_lines_start_with_the_local_time_the_service_sent_them() {
        let clock = |seconds| {
            let (hour, minute) =
                crate::util::native_file_time::local_hour_minute(seconds).expect("local time");
            format!("{hour:02}:{minute:02}")
        };

        let now = 1_785_419_112;
        let set = now - 2 * 60 * 60;
        let line =
            |text: &str, sent_at| String::from_utf16_lossy(&timed_line(w(text), sent_at, now));
        assert_eq!(
            line("[JIMAO] : Restart soon.", Some(set)),
            format!("{} [JIMAO] : Restart soon.", clock(set))
        );
        assert_eq!(
            line("[Boris] : hi", None),
            format!("{} [Boris] : hi", clock(now))
        );
        assert_eq!(line("\n", None), "\n", "the welcome's blank row");
    }

    fn w(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn commands() -> JolChatCommands {
        JolChatCommands {
            page: w("/page"),
            reply: w("/reply"),
            reply_short: w("/r"),
            online: w("/locate"),
        }
    }

    const ALL: JolDisplayFilters = JolDisplayFilters {
        latin: true,
        asian: true,
        buddies: false,
        clan: false,
    };

    fn sender<'a>(name: &'a str, clan: &'a str, operator: bool) -> JolSender<'a> {
        JolSender {
            operator,
            name,
            clan,
        }
    }

    #[test]
    fn the_language_gate_reads_the_text_unless_an_operator_or_setup() {
        let latin = JolDisplayFilters {
            asian: false,
            ..ALL
        };
        let asian = JolDisplayFilters {
            latin: false,
            ..ALL
        };
        let user = sender("Boris", "", false);

        assert!(language_gate(&user, false, &w("caf\u{e9} \u{ff}"), latin));
        assert!(!language_gate(&user, false, &w("\u{100}"), latin));
        assert!(language_gate(&user, false, &w("안"), asian));
        assert!(!language_gate(&user, false, &w("hi"), asian));
        assert!(language_gate(
            &sender("Tanya", "", true),
            false,
            &w("hi"),
            asian
        ));
        assert!(language_gate(&user, true, &w("hi"), asian));
    }

    #[test]
    fn the_buddy_and_clan_gate_follows_0x77d4c0() {
        let clan = JolDisplayFilters { clan: true, ..ALL };
        let buddies = JolDisplayFilters {
            buddies: true,
            ..ALL
        };
        let both = JolDisplayFilters {
            buddies: true,
            clan: true,
            ..ALL
        };
        let friend = ["Boris".to_owned()];
        let boris = sender("Boris", "RED", false);
        let tanya = sender("Tanya", "", false);

        assert!(buddy_clan_gate(&boris, Some("BLUE"), &[], ALL, true));
        assert!(buddy_clan_gate(&boris, Some("BLUE"), &[], clan, false));
        assert!(buddy_clan_gate(&boris, None, &[], both, true));

        assert!(buddy_clan_gate(&boris, Some("red"), &[], clan, true));
        assert!(!buddy_clan_gate(&boris, Some("BLUE"), &[], clan, true));
        assert!(buddy_clan_gate(&tanya, Some(""), &[], clan, true));

        assert!(buddy_clan_gate(&boris, Some(""), &friend, buddies, true));
        assert!(!buddy_clan_gate(
            &sender("boris", "", false),
            Some(""),
            &friend,
            buddies,
            true
        ));

        assert!(!buddy_clan_gate(&tanya, Some(""), &[], buddies, true));

        assert!(buddy_clan_gate(&tanya, Some(""), &[], both, true));
        assert!(buddy_clan_gate(&boris, Some("BLUE"), &friend, both, true));
        assert!(!buddy_clan_gate(&boris, Some("BLUE"), &[], both, true));
    }

    #[test]
    fn saved_filters_hide_no_chat_on_the_modern_pages() {
        let saved = JolPreferences {
            display_asian: 0,
            display_latin: 0,
            display_buddies: true,
            ..JolPreferences::default()
        };
        let tanya = sender("Tanya", "", false);
        let passes = |modern, text: &str| {
            let filters = JolDisplayFilters::new(&saved, modern);
            language_gate(&tanya, false, &w(text), filters)
                && buddy_clan_gate(&tanya, Some(""), &[], filters, true)
        };
        for text in ["hi", "안"] {
            assert!(passes(true, text), "{text}");
            assert!(!passes(false, text), "{text}");
        }
    }

    #[test]
    fn received_lines_take_their_sink_format_and_color() {
        let text = w("hi");
        let user = sender("Boris", "", false);
        let operator = sender("Tanya", "", true);
        assert_eq!(
            received_line(&user, &text, false, false),
            (w("[Boris] : hi"), PUBLIC_COLOR)
        );
        assert_eq!(
            received_line(&operator, &text, false, false),
            (w("[Tanya] : hi"), OPERATOR_COLOR)
        );
        assert_eq!(
            received_line(&user, &text, true, false),
            (w("Boris : hi"), PRIVATE_COLOR)
        );
        assert_eq!(
            received_line(&operator, &text, true, false),
            (w("Tanya : hi"), OPERATOR_COLOR)
        );
        assert_eq!(
            received_line(&operator, &text, false, true),
            (w("Tanya hi"), EMOTE_COLOR)
        );
        assert_eq!(
            received_line(&user, &text, true, true),
            (w("Boris hi"), PRIVATE_EMOTE_COLOR)
        );
    }

    #[test]
    fn page_takes_a_jim_name_of_at_most_24_units_and_needs_text() {
        let c = commands();
        assert_eq!(
            parse(&w("/PAGE  bob   hi there"), &c, false),
            JolChatLine::Page {
                name: w("bob"),
                text: w("hi there")
            }
        );
        let longest = "Commander_Tanya_of_Allie";
        assert_eq!(
            parse(&w(&format!("/page {longest} x")), &c, false),
            JolChatLine::Page {
                name: w(longest),
                text: w("x")
            }
        );
        assert_eq!(
            parse(&w(&format!("/page {longest}s x")), &c, false),
            JolChatLine::Notice("TXT_NAME_TOO_LONG")
        );
        assert_eq!(
            parse(&w("/page   "), &c, false),
            JolChatLine::Notice("TXT_NO_NAME_SPECIFIED")
        );
        assert_eq!(
            parse(&w("/page bob  "), &c, false),
            JolChatLine::Notice("TXT_CANT_SEND_BLANK_PAGE")
        );
    }

    #[test]
    fn reply_needs_a_previous_pager_and_skips_the_short_word_on_case_mismatch() {
        let c = commands();
        assert_eq!(
            parse(&w("/reply ok"), &c, false),
            JolChatLine::Notice("TXT_NO_ONE_WHOM_TO_REPLY")
        );
        assert_eq!(
            parse(&w("/reply ok"), &c, true),
            JolChatLine::Reply { text: w("ok") }
        );
        assert_eq!(
            parse(&w("/r ok"), &c, true),
            JolChatLine::Reply { text: w("ok") }
        );

        assert_eq!(
            parse(&w("/REPLY ok"), &c, true),
            JolChatLine::Reply { text: w("EPLY ok") }
        );
        assert_eq!(
            parse(&w("/r   "), &c, true),
            JolChatLine::Notice("TXT_CANT_SEND_BLANK_PAGE")
        );
    }

    #[test]
    fn locate_is_case_sensitive_and_truncates_names_to_24_units() {
        let c = commands();
        assert_eq!(
            parse(&w("/locate Commander_Tanya_of_Allies"), &c, false),
            JolChatLine::Locate {
                name: w("Commander_Tanya_of_Allie")
            }
        );
        assert_eq!(
            parse(&w("/locate "), &c, false),
            JolChatLine::Notice("TXT_NO_NAME")
        );
        assert_eq!(
            parse(&w("/LOCATE bob"), &c, false),
            JolChatLine::Say(w("/LOCATE bob"))
        );
    }

    #[test]
    fn lobby_lines_check_the_filters_between_reply_and_locate() {
        let c = commands();
        let filters = JolChatFilterCommands {
            buddy: w("/buddy"),
            clan: w("/clan"),
        };
        assert_eq!(
            parse_lobby(&w("/BUDDY now"), &c, &filters, false),
            JolLobbyChatLine::Filter(JolChatFilter::Buddy)
        );
        assert_eq!(
            parse_lobby(&w("/clan"), &c, &filters, false),
            JolLobbyChatLine::Filter(JolChatFilter::Clan)
        );

        assert_eq!(
            parse_lobby(&w("/reply x"), &c, &filters, false),
            JolLobbyChatLine::Line(JolChatLine::Notice("TXT_NO_ONE_WHOM_TO_REPLY"))
        );
        assert_eq!(
            parse_lobby(&w("/locate bob"), &c, &filters, false),
            JolLobbyChatLine::Line(JolChatLine::Locate { name: w("bob") })
        );
        assert_eq!(
            parse_lobby(&w("hello"), &c, &filters, false),
            JolLobbyChatLine::Line(JolChatLine::Say(w("hello")))
        );
        assert_eq!(JolChatFilter::Buddy.notice(false), "TXT_BUDDY_FITER_OFF");
    }

    #[test]
    fn submitted_lines_lose_only_trailing_line_breaks() {
        assert_eq!(trim_line_end(&w(" hi \r\n\n")), w(" hi "));
        assert!(trim_line_end(&w("\r\n")).is_empty());
    }

    #[test]
    fn echo_lines_use_the_native_formats() {
        assert_eq!(say_echo("me", &w("hi")), w("[me] hi"));
        assert_eq!(page_echo("me", &w("bob"), &w("hi")), w("[me > bob] hi"));
        assert_eq!(emote_echo("me", &w("waves")), w("me waves"));
    }
}
