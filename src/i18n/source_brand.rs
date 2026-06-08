pub(super) const INTERFACE_LANGUAGES: [&str; 2] = ["en", "ko"];

pub(crate) fn interface_language_tag(tag: &str) -> Option<&'static str> {
    INTERFACE_LANGUAGES
        .into_iter()
        .find(|supported| supported.eq_ignore_ascii_case(tag.trim()))
}

pub(super) fn han_line(text: &str) -> Option<usize> {
    text.lines().enumerate().find_map(|(index, line)| {
        line.chars()
            .any(|ch| {
                matches!(ch as u32,
                    0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF |
                    0x20000..=0x2EBEF | 0x2EBF0..=0x2EE5F | 0x2F800..=0x2FA1F |
                    0x30000..=0x323AF)
            })
            .then_some(index + 1)
    })
}

pub(super) fn retired_brand_lines(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.lines().enumerate().filter_map(|(index, line)| {
        line.split("\\n")
            .flat_map(|part| part.split(|ch: char| !ch.is_ascii_alphanumeric()))
            .any(|word| {
                matches!(
                    word.as_bytes(),
                    [b'v' | b'V', b'e' | b'E', b'r' | b'R', b'a' | b'A']
                )
            })
            .then_some(index + 1)
    })
}

pub(super) fn subtitle_retired_brand_line(bytes: &[u8]) -> Option<usize> {
    retired_brand_lines(&subtitle_text(bytes)).next()
}

pub(super) fn subtitle_han_line(bytes: &[u8]) -> Option<usize> {
    han_line(&subtitle_text(bytes))
}

fn subtitle_text(bytes: &[u8]) -> String {
    let little_endian = bytes.starts_with(&[0xff, 0xfe]);
    let big_endian = bytes.starts_with(&[0xfe, 0xff]);
    if !little_endian && !big_endian {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let units: Vec<_> = bytes
        .chunks_exact(2)
        .skip(1)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}
