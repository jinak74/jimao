use std::ffi::OsString;

use crate::assets::asset_manager::MediaArchiveMode;

const SCREEN_SIZE_UNSET: i32 = -1;

const SUBSTRING_SWITCHES: &[(&str, bool)] = &[
    ("-DESTNET", false),
    ("-SOCKET", false),
    ("-MPDEBUG", true),
    ("-DROP=", false),
    (SPEED_CONTROL_SWITCH, true),
    ("-DLINK1", true),
    ("-NETGEAR", true),
    ("-NOROUTER", true),
    ("-STEALTH", false),
    ("-MESSAGES", false),
    ("-ATTRACT", false),
];

const ACCEPTED_EXACT_SWITCHES: &[&str] = &["-JABBER", "-STR", "-NOSTR", "-RECORD", "-PLAY", "-O"];

const RA2_SWITCH: &str = "-RA2";

const USAGE_SWITCHES: &[&str] = &["/?", "-?", "-H", "/H"];

const CD_MEDIA_SWITCH: &str = "-CD";

const WINDOWED_SWITCH: &str = "-WIN";

const NO_AUDIO_SWITCH: &str = "-NOAUDIO";

const SPEED_CONTROL_SWITCH: &str = "-SPEEDCONTROL";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupExit {

    Usage,

    InvalidSwitch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetailStartupOptions {

    pub exit: Option<StartupExit>,

    pub media_archive_mode: MediaArchiveMode,

    pub windowed: bool,

    pub audio_enabled: bool,

    pub campaign_speed_control: bool,

    pub theme_and_eva_quiet: bool,

    pub screen_width: i32,

    pub screen_height: i32,
}

impl Default for RetailStartupOptions {
    fn default() -> Self {
        Self {
            exit: None,
            media_archive_mode: MediaArchiveMode::STOCK_DIGITAL,
            windowed: false,
            audio_enabled: true,
            campaign_speed_control: false,
            theme_and_eva_quiet: false,
            screen_width: SCREEN_SIZE_UNSET,
            screen_height: SCREEN_SIZE_UNSET,
        }
    }
}

impl RetailStartupOptions {
    fn apply(&mut self, recognized: RecognizedSwitch) {
        match recognized {
            RecognizedSwitch::Exit(exit) => {
                self.exit.get_or_insert(exit);
            }
            RecognizedSwitch::CdMedia => self.media_archive_mode = MediaArchiveMode::CdWildcard,
            RecognizedSwitch::Windowed => self.windowed = true,
            RecognizedSwitch::NoAudio => self.audio_enabled = false,
            RecognizedSwitch::SpeedControl => self.campaign_speed_control = true,
            RecognizedSwitch::ThemeAndEvaQuiet => self.theme_and_eva_quiet = true,
            RecognizedSwitch::ScreenSize { width, height } => {
                self.screen_width = width;
                if let Some(height) = height {
                    self.screen_height = height;
                }
            }
            RecognizedSwitch::NoLocalEffect => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecognizedSwitch {
    Exit(StartupExit),
    CdMedia,
    Windowed,
    NoAudio,
    SpeedControl,
    ThemeAndEvaQuiet,
    ScreenSize {
        width: i32,
        height: Option<i32>,
    },

    NoLocalEffect,
}

pub fn consume_retail_switches(arguments: Vec<OsString>) -> (RetailStartupOptions, Vec<OsString>) {
    let mut options = RetailStartupOptions::default();
    let mut passthrough = Vec::with_capacity(arguments.len());
    for argument in arguments {

        let normalized = argument.to_string_lossy().to_ascii_uppercase();
        let recognized = classify(&normalized);
        if recognized.is_empty() {
            passthrough.push(argument);
        }
        for switch in recognized {
            options.apply(switch);
        }
    }
    (options, passthrough)
}

fn classify(normalized: &str) -> Vec<RecognizedSwitch> {
    if normalized == NO_AUDIO_SWITCH {
        return vec![RecognizedSwitch::NoAudio];
    }
    if normalized == RA2_SWITCH {
        return vec![RecognizedSwitch::NoLocalEffect];
    }
    if ACCEPTED_EXACT_SWITCHES.contains(&normalized) {
        return vec![RecognizedSwitch::NoLocalEffect];
    }
    if USAGE_SWITCHES.contains(&normalized) {
        return vec![RecognizedSwitch::Exit(StartupExit::Usage)];
    }
    if normalized.contains(CD_MEDIA_SWITCH) {
        return vec![RecognizedSwitch::CdMedia];
    }
    let mut matched = Vec::with_capacity(SUBSTRING_SWITCHES.len());
    for &(switch, falls_through) in SUBSTRING_SWITCHES {
        if !normalized.contains(switch) {
            continue;
        }
        matched.push(if switch == SPEED_CONTROL_SWITCH {
            RecognizedSwitch::SpeedControl
        } else {
            RecognizedSwitch::NoLocalEffect
        });
        if !falls_through {
            return matched;
        }
    }

    if normalized.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {

        if let Some((width, height)) = scan_screen_size(normalized) {
            matched.push(RecognizedSwitch::ScreenSize { width, height });
        }
        return matched;
    }
    if normalized == WINDOWED_SWITCH {
        matched.push(RecognizedSwitch::Windowed);
        return matched;
    }

    if let Some(rest) = normalized.strip_prefix("-X") {
        matched.push(if rest.is_empty() {
            RecognizedSwitch::NoLocalEffect
        } else if rest.bytes().all(|byte| byte == b'Q') {
            RecognizedSwitch::ThemeAndEvaQuiet
        } else {
            RecognizedSwitch::Exit(StartupExit::InvalidSwitch)
        });
    }
    matched
}

fn scan_screen_size(normalized: &str) -> Option<(i32, Option<i32>)> {
    let after_dash = normalized.strip_prefix('-')?;
    let (width, rest) = scan_i32(after_dash);
    let width = width?;
    let Some(rest) = rest.strip_prefix('X') else {
        return Some((width, None));
    };
    Some((width, scan_i32(rest).0))
}

fn scan_i32(text: &str) -> (Option<i32>, &str) {
    let end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    (digits.parse::<i32>().ok(), rest)
}

pub fn usage_text() -> String {
    [
        "Usage: jimao [options]",
        "",
        "  -CD             Use the wildcard media-archive branch.",
        "  -WIN            No effect: full screen is a choice on the Options page.",
        "  -NOAUDIO        Disable music and sound output.",
        "  -ra2            Play original Red Alert 2.",
        "  -SPAWN          Start an offline CnCNet session from ./spawn.ini.",
        "  --mod <folder>  Play with the mod in that folder of Mods.",
        "  --no-mod        Play the original game, whatever config.toml says.",
        "  -? -h /? /h     Show this message.",
        "",
        "Other retail switches are accepted so a launch never fails on them,",
        "but are not applied yet: -<W>X<H>, -480, -16 (the window keeps",
        "whatever size it is given), -RECORD, -PLAY, -SOCKET, -DESTNET",
        "and the remaining net/debug flags.",
    ]
    .join("\n")
}

pub fn exit_text(exit: StartupExit) -> String {
    match exit {
        StartupExit::Usage => usage_text(),
        StartupExit::InvalidSwitch => {
            "***FATAL*** String Manager failed to initilaized properly".to_owned()
        }
    }
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    fn consume(arguments: &[&str]) -> (RetailStartupOptions, Vec<String>) {
        let (options, passthrough) =
            consume_retail_switches(arguments.iter().map(OsString::from).collect());
        (
            options,
            passthrough
                .into_iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect(),
        )
    }

    #[test]
    fn every_help_form_requests_usage_in_either_case() {
        for form in ["/?", "-?", "-h", "/h", "-H", "/H"] {
            let (options, rest) = consume(&[form]);
            assert_eq!(
                options.exit,
                Some(StartupExit::Usage),
                "{form} must request usage"
            );
            assert!(rest.is_empty(), "{form} must be consumed");
        }
    }

    #[test]
    fn cd_matches_as_a_substring_but_win_matches_whole_token() {

        assert_eq!(
            consume(&["-CD"]).0.media_archive_mode,
            MediaArchiveMode::CdWildcard
        );
        assert_eq!(
            consume(&["-cd"]).0.media_archive_mode,
            MediaArchiveMode::CdWildcard
        );
        assert_eq!(
            consume(&["-CDROM"]).0.media_archive_mode,
            MediaArchiveMode::CdWildcard
        );
        assert_eq!(
            consume(&["prefix-CDsuffix"]).0.media_archive_mode,
            MediaArchiveMode::CdWildcard
        );

        assert!(consume(&["-win"]).0.windowed);
        assert!(consume(&["-WIN"]).0.windowed);
        let (options, rest) = consume(&["-WINDOW"]);
        assert!(!options.windowed);
        assert_eq!(rest, vec!["-WINDOW".to_string()]);
    }

    #[test]
    fn numeric_switches_follow_the_sscanf_shape() {
        let (both, _) = consume(&["-1024X768"]);
        assert_eq!((both.screen_width, both.screen_height), (1024, 768));

        let (lower, _) = consume(&["-640x480"]);
        assert_eq!((lower.screen_width, lower.screen_height), (640, 480));

        let (four_eighty, _) = consume(&["-480"]);
        assert_eq!(four_eighty.screen_width, 480);
        assert_eq!(four_eighty.screen_height, SCREEN_SIZE_UNSET);
        let (sixteen, _) = consume(&["-16"]);
        assert_eq!(sixteen.screen_width, 16);
    }

    #[test]
    fn a_numeric_capture_value_is_not_eaten_as_a_screen_size() {

        let (options, rest) = consume(&["--width", "800", "--height", "600"]);
        assert_eq!(options.screen_width, SCREEN_SIZE_UNSET);
        assert_eq!(
            rest,
            vec![
                "--width".to_string(),
                "800".to_string(),
                "--height".to_string(),
                "600".to_string()
            ]
        );
    }

    #[test]
    fn accepted_switches_are_consumed_without_changing_anything() {
        let (options, rest) = consume(&[
            "-record",
            "-play",
            "-jabber",
            "-str",
            "-nostr",
            "-ATTRACT",
            "-MESSAGES",
            "-STEALTH",
            "-NOROUTER",
            "-NETGEAR",
            "-DLINK1",
            "-DROP=3",
            "-MPDEBUG",
            "-SOCKET1234",
            "-DESTNET",
            "-O",
            "-X",
        ]);
        assert!(rest.is_empty(), "every native switch must be consumed");
        assert_eq!(options, RetailStartupOptions::default());
    }

    #[test]
    fn x_with_only_qs_quiets_theme_and_eva() {
        assert!(consume(&["-xq"]).0.theme_and_eva_quiet);
        assert!(consume(&["-XQQQ"]).0.theme_and_eva_quiet);
        assert!(!consume(&["-X"]).0.theme_and_eva_quiet);
    }

    #[test]
    fn x_with_anything_but_qs_ends_the_launch_and_the_first_exit_wins() {

        assert_eq!(consume(&["-XQA"]).0.exit, Some(StartupExit::InvalidSwitch));
        assert_eq!(consume(&["-x1"]).0.exit, Some(StartupExit::InvalidSwitch));
        assert_eq!(consume(&["-X"]).0.exit, None);

        assert_eq!(
            exit_text(StartupExit::InvalidSwitch),
            "***FATAL*** String Manager failed to initilaized properly"
        );

        assert_eq!(consume(&["-?", "-XA"]).0.exit, Some(StartupExit::Usage));
        assert_eq!(
            consume(&["-XA", "-?"]).0.exit,
            Some(StartupExit::InvalidSwitch)
        );
    }

    #[test]
    fn a_falling_through_switch_reaches_the_later_tests() {

        assert!(consume(&["-MPDEBUG-SPEEDCONTROL"]).0.campaign_speed_control);

        let (both, rest) = consume(&["-1024X768-SPEEDCONTROL"]);
        assert!(both.campaign_speed_control);
        assert_eq!((both.screen_width, both.screen_height), (1024, 768));
        assert!(rest.is_empty());

        assert_eq!(
            consume(&["-XQ-NOROUTER"]).0.exit,
            Some(StartupExit::InvalidSwitch)
        );

        assert!(!consume(&["-DROP=-SPEEDCONTROL"]).0.campaign_speed_control);
    }

    #[test]
    fn speed_control_retains_the_native_case_insensitive_substring_switch() {
        assert!(!consume(&[]).0.campaign_speed_control);
        let (options, rest) = consume(&["prefix-speedcontrolsuffix", "-WIN", "--other"]);
        assert!(options.campaign_speed_control);
        assert!(options.windowed);
        assert_eq!(rest, ["--other"]);
    }
}
