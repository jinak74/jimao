#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatLanguage {
    English,
    SimplifiedChinese,
    TraditionalChinese,
    Japanese,
    Korean,
    German,
    French,
    Spanish,
    Portuguese,
    Russian,
    Arabic,
    Thai,
    Turkish,
    Swedish,
}

const LANGUAGE_TAGS: [(ChatLanguage, &str); 14] = [
    (ChatLanguage::English, "en"),
    (ChatLanguage::SimplifiedChinese, "zh-Hans"),
    (ChatLanguage::TraditionalChinese, "zh-Hant"),
    (ChatLanguage::Japanese, "ja"),
    (ChatLanguage::Korean, "ko"),
    (ChatLanguage::German, "de"),
    (ChatLanguage::French, "fr"),
    (ChatLanguage::Spanish, "es"),
    (ChatLanguage::Portuguese, "pt"),
    (ChatLanguage::Russian, "ru"),
    (ChatLanguage::Arabic, "ar"),
    (ChatLanguage::Thai, "th"),
    (ChatLanguage::Turkish, "tr"),
    (ChatLanguage::Swedish, "sv"),
];

const TARGETS: [ChatLanguage; 2] = [ChatLanguage::English, ChatLanguage::Korean];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChatTranslation {

    pub(crate) language: Option<ChatLanguage>,

    pub(crate) in_matches: bool,
}

impl Default for ChatTranslation {
    fn default() -> Self {
        Self {
            language: None,
            in_matches: true,
        }
    }
}

impl ChatTranslation {

    pub(crate) fn target(
        self,
        text: &[u16],
        in_match: bool,
        shown_in: Option<ChatLanguage>,
    ) -> Option<ChatLanguage> {
        self.language.filter(|&language| {
            TARGETS.contains(&language)
                && (self.in_matches || !in_match)
                && shown_in != Some(language)
                && language.needs(text)
        })
    }

    pub(crate) fn shows(self, target: ChatLanguage, reply: &ChatReply) -> bool {
        TARGETS.contains(&target) && self.language == Some(target) && reply.source != Some(target)
    }
}

pub(crate) const MARKER: &str = "» ";

const MAX_NOTE_UNITS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatReply {
    pub(crate) text: String,

    pub(crate) source: Option<ChatLanguage>,
}

pub(crate) fn without_note(text: &str) -> &str {
    text.strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
        .filter(|(note, _)| note.encode_utf16().count() <= MAX_NOTE_UNITS)
        .map_or(text, |(_, translation)| translation)
}

fn script_language(ch: char) -> Option<ChatLanguage> {
    match u32::from(ch) {
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9D => Some(ChatLanguage::Japanese),
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => {
            Some(ChatLanguage::Korean)
        }
        0x0400..=0x052F => Some(ChatLanguage::Russian),
        0x0E00..=0x0E7F => Some(ChatLanguage::Thai),
        0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            Some(ChatLanguage::Arabic)
        }
        _ => None,
    }
}

fn distinct_language(text: &[u16]) -> Option<ChatLanguage> {
    char::decode_utf16(text.iter().copied())
        .filter_map(Result::ok)
        .filter(|ch| ch.is_alphabetic())
        .find_map(script_language)
}

pub(crate) fn only_repeats(original: &str, translated: &str) -> bool {
    fn letters(text: &str) -> impl Iterator<Item = char> {
        text.chars()
            .filter(|ch| ch.is_alphanumeric())
            .flat_map(char::to_lowercase)
    }
    letters(original).eq(letters(translated))
}

impl ChatLanguage {

    pub(crate) fn all() -> impl Iterator<Item = Self> {
        TARGETS.into_iter()
    }

    pub(crate) fn tag(self) -> &'static str {
        LANGUAGE_TAGS
            .into_iter()
            .find_map(|(language, tag)| (language == self).then_some(tag))
            .expect("every language is listed")
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Korean => "조선어",
            _ => self.tag(),
        }
    }

    pub(crate) fn from_tag(text: &str) -> Option<Self> {
        LANGUAGE_TAGS
            .into_iter()
            .find_map(|(language, tag)| tag.eq_ignore_ascii_case(text).then_some(language))
    }

    pub(crate) fn from_target_tag(text: &str) -> Option<Self> {
        Self::from_tag(text).filter(|language| TARGETS.contains(language))
    }

    pub(crate) fn of_interface(tag: &str) -> Option<Self> {
        let tags = TARGETS.map(Self::tag);
        crate::i18n::best_match(&tags, std::iter::once(tag)).map(|index| TARGETS[index])
    }

    pub(crate) fn needs(self, text: &[u16]) -> bool {
        let (own, other) = char::decode_utf16(text.iter().copied())
            .filter_map(Result::ok)
            .filter(|ch| ch.is_alphabetic())
            .fold((false, false), |(own, other), ch| {
                let ours = self.writes(ch);
                (own || ours, other || !ours)
            });
        if other && (self.writes('a') || !own) {
            return true;
        }
        own && match self {
            Self::English | Self::Russian | Self::Arabic | Self::Thai => false,

            Self::SimplifiedChinese | Self::TraditionalChinese => {
                matches!(distinct_language(text), Some(Self::Japanese | Self::Korean))
            }
            Self::Japanese | Self::Korean => distinct_language(text) != Some(self),
            _ => true,
        }
    }

    fn writes(self, ch: char) -> bool {
        let code = u32::from(ch);
        match self {
            Self::English
            | Self::German
            | Self::French
            | Self::Spanish
            | Self::Portuguese
            | Self::Swedish => code < 0x100,
            Self::Turkish => code < 0x100 || matches!(ch, 'Ğ' | 'ğ' | 'İ' | 'ı' | 'Ş' | 'ş'),
            Self::SimplifiedChinese | Self::TraditionalChinese | Self::Japanese | Self::Korean => {
                crate::i18n::is_cjk_sized(code)
            }
            Self::Russian | Self::Arabic | Self::Thai => script_language(ch) == Some(self),
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn w(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn readers_get_lines_in_another_script_or_that_may_be_another_language() {
        use ChatLanguage::*;
        // 한자 범위의 첫 부호. 글자 자체는 소스에 적지 않는다.
        let han = char::from_u32(0x4E00).unwrap().to_string();
        assert!(SimplifiedChinese.needs(&w("rush his ore miners")));
        assert!(!SimplifiedChinese.needs(&w(&format!("{han} gg"))));
        assert!(SimplifiedChinese.needs(&w("방어 없어요")));
        assert!(!SimplifiedChinese.needs(&w("100% :)")));
        assert!(Japanese.needs(&w(&han)));
        assert!(!Japanese.needs(&w("ぼうぎょがない")));
        assert!(English.needs(&w(&han)));
        assert!(English.needs(&w("şimdi üssüne saldır")));

        assert!(!English.needs(&w("ataca sus mineros")));
        assert!(German.needs(&w("ataca sus mineros")));
        assert!(Russian.needs(&w("rush his ore miners")));
        assert!(!Russian.needs(&w("раш на руду, GI рядом")));
        assert!(!Thai.needs(&w("บุกฐานเลย gg")));

        assert!(Arabic.needs(&w("תקפו את הבסיס")));
    }

    #[test]
    fn match_chat_is_sent_only_while_translate_in_matches_is_on() {
        let line = w("rush his ore miners");
        let korean = Some(ChatLanguage::Korean);
        let mut chat = ChatTranslation {
            language: korean,
            ..ChatTranslation::default()
        };
        assert_eq!(chat.target(&line, true, None), korean);
        chat.in_matches = false;
        assert_eq!(chat.target(&line, true, None), None);
        assert_eq!(chat.target(&line, false, None), korean);
        assert_eq!(ChatTranslation::default().target(&line, false, None), None);
    }

    #[test]
    fn a_lobby_line_shown_in_the_chosen_language_is_not_sent() {
        use ChatLanguage::*;
        let chat = |language| ChatTranslation {
            language: Some(language),
            ..ChatTranslation::default()
        };
        let interface = ChatLanguage::of_interface;
        let korean = w("접속한 선수 12명");
        assert_eq!(
            chat(Korean).target(&korean, false, interface("ko-KR")),
            None
        );

        let english = w("12 players online");
        assert_eq!(
            chat(Korean).target(&english, false, interface("en")),
            Some(Korean)
        );
        assert_eq!(interface("zh-CN"), None);
        assert_eq!(interface("vi"), None);
    }

    #[test]
    fn foreign_source_languages_are_still_recognized_but_cannot_be_selected() {
        use ChatLanguage::*;
        assert_eq!(ChatLanguage::all().collect::<Vec<_>>(), [English, Korean]);
        assert_eq!(ChatLanguage::from_target_tag("KO"), Some(Korean));
        assert_eq!(ChatLanguage::from_target_tag("zh-Hans"), None);
        assert_eq!(ChatLanguage::from_tag("zh-Hans"), Some(SimplifiedChinese));
        assert_eq!(
            ChatTranslation {
                language: Some(German),
                ..ChatTranslation::default()
            }
            .target(&w("rush his ore miners"), false, None),
            None
        );
    }

    #[test]
    fn the_note_naming_the_source_language_is_dropped() {
        assert_eq!(without_note("[태국어에서 옮김] 광산"), "광산");
        assert_eq!(without_note("광산"), "광산");
        assert_eq!(without_note("[gg"), "[gg");
        let long = format!("[{}] 가", "x".repeat(41));
        assert_eq!(without_note(&long), long);
    }

    #[test]
    fn a_reply_shows_only_in_its_chosen_target_and_not_from_it() {
        use ChatLanguage::*;
        let reply = |source| ChatReply {
            text: "적 기지를 공격하십시오.".into(),
            source,
        };
        let chat = |language| ChatTranslation {
            language,
            ..ChatTranslation::default()
        };
        assert!(chat(Some(Korean)).shows(Korean, &reply(Some(German))));
        assert!(chat(Some(Korean)).shows(Korean, &reply(None)));
        assert!(!chat(Some(Korean)).shows(Korean, &reply(Some(Korean))));
        assert!(!chat(Some(English)).shows(Korean, &reply(Some(German))));
        assert!(!chat(Some(German)).shows(German, &reply(Some(English))));
        assert!(!chat(None).shows(Korean, &reply(Some(German))));
    }
}
