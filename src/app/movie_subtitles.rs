use crate::assets::asset_manager::AssetManager;
use crate::util::native_string::{
    crt_wcstol, crt_wcstoul, wcs_eq_ignore_case, wcs_starts_with_ignore_case, wcstrim,
};

const SUBTITLE_FILE: &str = "subtitlemd.txt";
const SUBTITLE_FILE_RA2: &str = "subtitle.txt";

pub(crate) const BAND_WIDTH: i32 = 640;
pub(crate) const BAND_HEIGHT: i32 = 255;

const LINE_UNITS: usize = 0x400;

const SPACE: u16 = b' ' as u16;
const SEMICOLON: u16 = b';' as u16;
const EQUALS: u16 = b'=' as u16;
const QUOTE: u16 = b'"' as u16;
const COMMA: u16 = b',' as u16;
const COLON: u16 = b':' as u16;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubtitleAlign {
    Left,
    Right,
    Center,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subtitle {

    pub(crate) time: u32,

    pub(crate) duration: u32,

    pub(crate) color: u32,

    pub(crate) line: i32,

    pub(crate) align: SubtitleAlign,

    pub(crate) text: Option<String>,
}

impl Default for Subtitle {
    fn default() -> Self {
        Self {
            time: 0,
            duration: 1200,
            color: 0x00FF_FFFF,
            line: 15,
            align: SubtitleAlign::Center,
            text: None,
        }
    }
}

impl Subtitle {

    pub(crate) fn rgb(&self) -> [u8; 3] {
        [
            (self.color >> 16) as u8,
            (self.color >> 8) as u8,
            self.color as u8,
        ]
    }
}

struct Lines<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Lines<'_> {

    fn next_line(&mut self) -> (Vec<u16>, bool) {
        let mut line = Vec::new();
        while line.len() < LINE_UNITS {
            let Some(pair) = self.bytes.get(self.pos..self.pos + 2) else {
                return (line, true);
            };
            self.pos += 2;
            let unit = u16::from_le_bytes([pair[0], pair[1]]);
            if unit == u16::from(b'\n') {
                break;
            }
            if unit != u16::from(b'\r') {
                line.push(unit);
            }
        }
        (line, false)
    }
}

pub(crate) fn cues_for_movie(assets: Option<&AssetManager>, movie: &str) -> Option<Vec<Subtitle>> {

    let game_file = assets.and_then(|assets| {
        if crate::util::ra2_launch::enabled() {
            assets
                .get_ref(SUBTITLE_FILE_RA2)
                .or_else(|| assets.get_ref(SUBTITLE_FILE))
        } else {
            assets.get_ref(SUBTITLE_FILE)
        }
    });
    cues_from(crate::i18n::subtitle_file().as_deref(), game_file, movie)
}

fn cues_from(language: Option<&[u8]>, game: Option<&[u8]>, movie: &str) -> Option<Vec<Subtitle>> {
    language
        .and_then(|file| movie_subtitles(file, movie))
        .or_else(|| game.and_then(|file| movie_subtitles(file, movie)))
}

pub(crate) fn movie_subtitles(file: &[u8], movie: &str) -> Option<Vec<Subtitle>> {

    let movie: Vec<u16> = movie.encode_utf16().take(0x20).collect();
    let (begin, end) = (wide("BeginMovie"), wide("EndMovie"));
    let mut lines = Lines {
        bytes: file,
        pos: 2,
    };
    loop {
        let (line, ended) = lines.next_line();
        let line = wcstrim(&line);
        if line.is_empty() || line[0] == SEMICOLON {
            if ended {
                return None;
            }
            continue;
        }
        if !wcs_starts_with_ignore_case(line, &begin) {
            continue;
        }
        let Some(space) = line.iter().position(|unit| *unit == SPACE) else {
            continue;
        };
        if wcs_eq_ignore_case(wcstrim(&line[space..]), &movie) {
            break;
        }
    }
    let mut cues = Vec::new();
    loop {
        let (line, ended) = lines.next_line();
        let line = wcstrim(&line);
        if !line.is_empty() && line[0] != SEMICOLON {
            if line[0] == u16::from(b'<') && line.last() == Some(&u16::from(b'>')) {
                let fields = wcstrim(&line[1..line.len() - 1]);
                let mut cue = Subtitle::default();
                if !fields.is_empty() && parse_fields(fields, &mut cue) {
                    cues.push(cue);
                }
            } else if wcs_starts_with_ignore_case(line, &end) {
                break;
            }
        }

        if ended {
            break;
        }
    }
    (!cues.is_empty()).then_some(cues)
}

fn parse_fields(fields: &[u16], cue: &mut Subtitle) -> bool {
    let mut rest = fields;
    loop {
        let Some(equals) = rest.iter().position(|unit| *unit == EQUALS) else {
            return false;
        };
        let key = wcstrim(&rest[..equals]);
        let after = wcstrim(&rest[equals + 1..]);
        let (value, next) = if after.first() == Some(&QUOTE) {
            let Some(close) = after[1..].iter().position(|unit| *unit == QUOTE) else {
                return false;
            };
            let tail = wcstrim(&after[close + 2..]);
            (
                &after[1..close + 1],
                tail.strip_prefix(&[COMMA]).unwrap_or(tail),
            )
        } else {
            match after.iter().position(|unit| matches!(*unit, COMMA | SPACE)) {
                Some(end) => (&after[..end], &after[end + 1..]),
                None => (after, &[][..]),
            }
        };
        if key.is_empty() {
            return false;
        }
        apply_field(key, value, cue);
        rest = wcstrim(next);
        if rest.is_empty() {
            return true;
        }
    }
}

fn apply_field(key: &[u16], value: &[u16], cue: &mut Subtitle) {
    let is = |name: &str| wcs_eq_ignore_case(key, &wide(name));
    if is("Time") {
        cue.time = clock(value);
    } else if is("Duration") {
        let duration = clock(value);
        if duration > 0 {
            cue.duration = duration;
        }
    } else if is("Position") {

        let mut align = value;
        if let Some(colon) = value.iter().position(|unit| *unit == COLON) {
            cue.line = crt_wcstol(&value[..colon], 0);
            align = &value[colon + 1..];
        }

        cue.align = if wcs_eq_ignore_case(align, &wide("Left")) {
            SubtitleAlign::Left
        } else if wcs_eq_ignore_case(align, &wide("Right")) {
            SubtitleAlign::Right
        } else {
            SubtitleAlign::Center
        };
    } else if is("Color") {

        let mut parts = colon_fields(value);
        let [r, g, b] = [(); 3].map(|_| parts.next().map_or(0, |part| crt_wcstoul(part, 10)) as u8);
        cue.color = u32::from_be_bytes([0, r, g, b]);
    } else if is("Text") {
        cue.text = Some(String::from_utf16_lossy(value));
    }
}

fn colon_fields(value: &[u16]) -> impl Iterator<Item = &[u16]> {
    value.split(|unit| *unit == COLON)
}

fn clock(value: &[u16]) -> u32 {
    let mut parts = colon_fields(&value[..value.len().min(11)]);
    let [hours, minutes, seconds, hundredths] =
        [(); 4].map(|_| parts.next().map_or(0, |part| crt_wcstoul(part, 10)));
    let whole = hours
        .wrapping_mul(60)
        .wrapping_add(minutes)
        .wrapping_mul(60)
        .wrapping_add(seconds)
        .wrapping_mul(60);
    (hundredths.wrapping_mul(60) / 100).wrapping_add(whole)
}

pub(crate) struct SubtitleTrack {
    cues: Vec<Subtitle>,
    next: usize,
    shown: Option<usize>,

    ticks_per_frame: u32,
}

impl SubtitleTrack {

    pub(crate) fn new(cues: Vec<Subtitle>, fps_num: u32, fps_den: u32) -> Option<Self> {
        let fps = fps_num.checked_div(fps_den)?;
        Some(Self {
            cues,
            next: 0,
            shown: None,
            ticks_per_frame: 60u32.checked_div(fps)?,
        })
    }

    pub(crate) fn advance(&mut self, frame: u32) {
        self.advance_with(frame, |_| {});
    }

    pub(crate) fn advance_with(&mut self, frame: u32, mut on_cue: impl FnMut(&Subtitle)) {
        let now = frame.wrapping_mul(self.ticks_per_frame);
        while self.cues.get(self.next).is_some_and(|cue| cue.time <= now) {
            self.shown = Some(self.next);
            self.next += 1;
            on_cue(&self.cues[self.next - 1]);
        }
        if self
            .shown()
            .is_some_and(|cue| cue.time.wrapping_add(cue.duration) <= now)
        {
            self.shown = None;
        }
    }

    pub(crate) fn shown(&self) -> Option<&Subtitle> {
        self.shown.map(|index| &self.cues[index])
    }
}

pub(crate) fn text_origin(
    cue: &Subtitle,
    text_width: i32,
    line_height: i32,
    movie_w: i32,
    movie_h: i32,
) -> [i32; 2] {
    let x = match cue.align {
        SubtitleAlign::Left => 0,
        SubtitleAlign::Right => BAND_WIDTH - text_width,
        SubtitleAlign::Center => (BAND_WIDTH - text_width) / 2,
    };
    [
        (movie_w - BAND_WIDTH) / 2 + x,
        movie_h - BAND_HEIGHT + cue.line.wrapping_sub(1).wrapping_mul(line_height),
    ]
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn file(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    }

    #[test]
    fn a_movie_section_yields_its_cues_with_native_defaults() {
        let text = "; comment\r\nBeginMovie OTHER\r\n<Text=\"no\">\r\nEndMovie\r\n\
                    beginmovie  allies1 \r\n\
                    <Time=00:01:02:50, Duration=00:00:04:00, Position=14:Left, Color=255:128:0, Text=\"Hold, then go\">\r\n\
                    <Text=\"defaults\">\r\n\
                    <Time 00:00:01:00>\r\n\
                    ENDMOVIE\r\n<Text=\"after\">\r\n";
        let cues = movie_subtitles(&file(text), "ALLIES1").unwrap();
        assert_eq!(cues.len(), 2, "the field without '=' drops its cue");
        assert_eq!(
            cues[0],
            Subtitle {
                time: (62 * 60) + 30,
                duration: 240,
                color: 0xFF8000,
                line: 14,
                align: SubtitleAlign::Left,
                text: Some("Hold, then go".into()),
            }
        );
        assert_eq!(cues[1].text.as_deref(), Some("defaults"));
        assert_eq!((cues[1].duration, cues[1].line), (1200, 15));
        assert_eq!(cues[1].align, SubtitleAlign::Center);
        assert!(movie_subtitles(&file(text), "SOV01").is_none());
    }

    #[test]
    fn a_languages_subtitles_come_before_the_games() {
        let cue = |movie: &str, text: &str| {
            file(&format!(
                "BeginMovie {movie}\r\n<Text=\"{text}\">\r\nEndMovie\r\n"
            ))
        };
        let language = cue("ALLIES1", "own");
        let game = [cue("ALLIES1", "game"), cue("SOV01", "game")];
        let text = |movie: &str, game: &[u8]| {
            cues_from(Some(&language), Some(game), movie).unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        assert_eq!(text("ALLIES1", &game[0]), "own");
        assert_eq!(text("SOV01", &game[1]), "game");
        assert!(cues_from(None, None, "ALLIES1").is_none());
    }

    #[test]
    fn the_shown_cue_follows_bink_frame_time() {
        let cue = |time, duration| Subtitle {
            time,
            duration,
            ..Subtitle::default()
        };

        let mut track =
            SubtitleTrack::new(vec![cue(8, 8), cue(8, 100), cue(40, 4)], 15, 1).unwrap();
        track.advance(1);
        assert!(track.shown().is_none());

        track.advance(2);
        assert_eq!(track.shown().unwrap().duration, 100);
        track.advance(10);
        assert_eq!(track.shown().unwrap().time, 40);

        track.advance(11);
        assert!(track.shown().is_none());
    }

    #[test]
    fn callbacks_deliver_preload_and_catchup_cues_once() {
        let cue = |time, text: &str| Subtitle {
            time,
            duration: 4,
            text: Some(text.to_owned()),
            ..Subtitle::default()
        };
        let mut track = SubtitleTrack::new(
            vec![cue(0, "first"), cue(8, "second"), cue(8, "third")],
            15,
            1,
        )
        .unwrap();
        let mut delivered = Vec::new();
        track.advance_with(1, |cue| delivered.push(cue.text.clone().unwrap()));
        track.advance_with(1, |cue| delivered.push(cue.text.clone().unwrap()));
        assert_eq!(delivered, ["first"]);
        track.advance_with(3, |cue| delivered.push(cue.text.clone().unwrap()));
        assert_eq!(delivered, ["first", "second", "third"]);
        assert!(
            track.shown().is_none(),
            "expired video overlays still deliver HUD cues"
        );
        track.advance_with(3, |_| panic!("same frame must not repost"));
    }

    #[test]
    fn replay_starts_a_fresh_callback_cursor_and_no_cues_stay_disabled() {
        let bytes = file("BeginMovie RADAR\n<Time=00:00:00:00, Text=\"test\">\nEndMovie");
        for _ in 0..2 {
            let mut track =
                SubtitleTrack::new(movie_subtitles(&bytes, "RADAR").unwrap(), 15, 1).unwrap();
            let mut delivered = 0;
            track.advance_with(1, |_| delivered += 1);
            track.advance_with(2, |_| delivered += 1);
            assert_eq!(delivered, 1);
        }
        assert!(movie_subtitles(&bytes, "NO_SUBTITLES").is_none());
        assert!(movie_subtitles(&file(""), "RADAR").is_none());
    }

    #[test]
    fn text_sits_on_its_line_in_the_band_at_the_movie_bottom() {
        let cue = Subtitle {
            line: 14,
            align: SubtitleAlign::Right,
            ..Subtitle::default()
        };

        assert_eq!(text_origin(&cue, 100, 17, 800, 600), [80 + 540, 345 + 221]);
        let centred = Subtitle::default();
        assert_eq!(text_origin(&centred, 101, 17, 640, 480), [269, 225 + 238]);
    }
}
