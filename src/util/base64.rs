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

    let mut sextet_buf: Vec<u8> = Vec::with_capacity(input.len());
    let mut padding: usize = 0;

    for ch in input.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if ch == '=' {
            padding += 1;
            continue;
        }
        if padding > 0 {
            return Err("Invalid base64: data after padding".into());
        }
        let val = sextet(ch).ok_or_else(|| format!("Invalid base64 character: {ch:?}"))?;
        sextet_buf.push(val);
    }

    if !(sextet_buf.len() + padding).is_multiple_of(4) {
        return Err(format!(
            "Invalid base64: length {} (+ {} padding) is not a multiple of 4",
            sextet_buf.len(),
            padding
        ));
    }

    let full_groups: usize = sextet_buf.len() / 4;
    let remainder: usize = sextet_buf.len() % 4;
    let mut output: Vec<u8> = Vec::with_capacity(full_groups * 3 + 2);

    for group in sextet_buf.chunks(4) {
        if group.len() == 4 {
            let combined: u32 = (group[0] as u32) << 18
                | (group[1] as u32) << 12
                | (group[2] as u32) << 6
                | (group[3] as u32);
            output.push((combined >> 16) as u8);
            output.push((combined >> 8) as u8);
            output.push(combined as u8);
        } else if group.len() == 3 {

            let combined: u32 =
                (group[0] as u32) << 18 | (group[1] as u32) << 12 | (group[2] as u32) << 6;
            output.push((combined >> 16) as u8);
            output.push((combined >> 8) as u8);
        } else if group.len() == 2 {

            let combined: u32 = (group[0] as u32) << 18 | (group[1] as u32) << 12;
            output.push((combined >> 16) as u8);
        }
    }

    if remainder == 0 && padding > 0 {
        let trim: usize = output.len().saturating_sub(padding);
        output.truncate(trim);
    }

    Ok(output)
}

fn sextet(ch: char) -> Option<u8> {
    match ch {
        'A'..='Z' => Some(ch as u8 - b'A'),
        'a'..='z' => Some(ch as u8 - b'a' + 26),
        '0'..='9' => Some(ch as u8 - b'0' + 52),
        '+' => Some(62),
        '/' => Some(63),
        _ => None,
    }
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
