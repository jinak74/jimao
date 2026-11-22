#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    if input.is_ascii() {
        decode_units(input.len(), input.bytes().map(ascii_unit))
    } else {
        decode_units(input.len(), input.chars().map(char_unit))
    }
}

enum Unit {
    Skip,
    Pad,
    Value(u8),
    Bad(char),
}

fn ascii_unit(byte: u8) -> Unit {
    if byte.is_ascii_whitespace() {
        Unit::Skip
    } else if byte == b'=' {
        Unit::Pad
    } else {
        let value = SEXTET[usize::from(byte)];
        if value < 64 {
            Unit::Value(value)
        } else {
            Unit::Bad(char::from(byte))
        }
    }
}

fn char_unit(ch: char) -> Unit {
    if ch.is_ascii_whitespace() {
        Unit::Skip
    } else if ch == '=' {
        Unit::Pad
    } else if let Some(value) = sextet(ch) {
        Unit::Value(value)
    } else {
        Unit::Bad(ch)
    }
}

fn decode_units(len: usize, units: impl Iterator<Item = Unit>) -> Result<Vec<u8>, String> {
    let mut group = [0u8; 4];
    let mut filled = 0usize;
    let mut sextets = 0usize;
    let mut padding = 0usize;
    let mut output = Vec::with_capacity(len / 4 * 3);

    for unit in units {
        match unit {
            Unit::Skip => continue,
            Unit::Pad => {
                padding += 1;
                continue;
            }
            Unit::Bad(ch) => {
                return Err(format!("Invalid base64 character: {ch:?}"));
            }
            Unit::Value(val) => {
                if padding > 0 {
                    return Err("Invalid base64: data after padding".into());
                }
                group[filled] = val;
                filled += 1;
                sextets += 1;
                if filled == 4 {
                    push_decoded(&mut output, &group, 3);
                    filled = 0;
                }
            }
        }
    }

    if !(sextets + padding).is_multiple_of(4) {
        return Err(format!(
            "Invalid base64: length {} (+ {} padding) is not a multiple of 4",
            sextets, padding
        ));
    }

    if filled == 3 {
        group[3] = 0;
        push_decoded(&mut output, &group, 2);
    } else if filled == 2 {
        group[2] = 0;
        group[3] = 0;
        push_decoded(&mut output, &group, 1);
    } else if filled == 0 && padding > 0 {
        output.truncate(output.len().saturating_sub(padding));
    }

    Ok(output)
}

fn push_decoded(output: &mut Vec<u8>, group: &[u8; 4], bytes: usize) {
    let combined = (u32::from(group[0]) << 18)
        | (u32::from(group[1]) << 12)
        | (u32::from(group[2]) << 6)
        | u32::from(group[3]);
    output.push((combined >> 16) as u8);
    if bytes >= 2 {
        output.push((combined >> 8) as u8);
    }
    if bytes == 3 {
        output.push(combined as u8);
    }
}

const SEXTET: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut index = 0u8;
    while index < 26 {
        table[(b'A' + index) as usize] = index;
        table[(b'a' + index) as usize] = index + 26;
        index += 1;
    }
    index = 0;
    while index < 10 {
        table[(b'0' + index) as usize] = index + 52;
        index += 1;
    }
    table[b'+' as usize] = 62;
    table[b'/' as usize] = 63;
    table
};

fn sextet(ch: char) -> Option<u8> {
    let Ok(byte) = u8::try_from(u32::from(ch)) else {
        return None;
    };
    let value = SEXTET[usize::from(byte)];
    (value < 64).then_some(value)
}

pub(crate) fn packed_section_bytes(input: &str) -> impl Iterator<Item = u8> + '_ {
    let mut chars = input.chars();
    std::iter::from_fn(move || {
        let group = [
            Some(chars.next()?),
            chars.next(),
            chars.next(),
            chars.next(),
        ];
        let mut bits = 0u32;
        let mut count = 0;
        for ch in group.into_iter().flatten().take_while(|&ch| ch != '=') {
            if let Some(value) = sextet(ch) {
                bits |= u32::from(value) << (18 - 6 * count);
                count += 1;
            }
        }

        let bytes = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        Some(
            bytes
                .into_iter()
                .take(1 + usize::from(count >= 3) + usize::from(count == 4)),
        )
    })
    .flatten()
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let combined = u32::from(group[0]) << 16
            | u32::from(*group.get(1).unwrap_or(&0)) << 8
            | u32::from(*group.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= group.len() {
                out.push(ALPHABET[(combined >> (18 - 6 * index) & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn test_hello() {

        assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello".to_vec());
    }

    #[test]
    fn test_whitespace_handling() {

        let input = "SGVs\n  bG8=\n";
        assert_eq!(base64_decode(input).unwrap(), b"Hello".to_vec());
    }

    #[test]
    fn test_invalid_char() {
        assert!(base64_decode("SGVs!G8=").is_err());
    }

    #[test]
    fn test_binary_roundtrip() {

        let result: Vec<u8> = base64_decode("AP+A").unwrap();
        assert_eq!(result, vec![0x00, 0xFF, 0x80]);
    }
}
