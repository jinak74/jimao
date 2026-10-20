use std::borrow::Cow;

pub fn widen_bytes(bytes: &[u8]) -> String {

    if bytes.is_ascii() {
        return String::from_utf8(bytes.to_vec()).expect("ASCII is UTF-8");
    }
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

pub fn narrow_widened(text: &str) -> Vec<u8> {
    if text.is_ascii() {
        return text.as_bytes().to_vec();
    }
    text.chars()
        .map(|scalar| u8::try_from(u32::from(scalar)).unwrap_or(b'?'))
        .collect()
}

pub fn decode_widened_utf8(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let mut bytes = narrow_widened(text);
    if let Err(error) = std::str::from_utf8(&bytes) {

        if error.error_len().is_some() {
            return Cow::Borrowed(text);
        }
        bytes.truncate(error.valid_up_to());
    }

    if bytes.is_ascii() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(String::from_utf8(bytes).expect("checked as UTF-8 above"))
}

pub fn with_ascii_uppercase<R>(text: &str, f: impl FnOnce(&str) -> R) -> R {
    with_ascii_case(text, true, f)
}

pub fn with_ascii_lowercase<R>(text: &str, f: impl FnOnce(&str) -> R) -> R {
    with_ascii_case(text, false, f)
}

fn with_ascii_case<R>(text: &str, upper: bool, f: impl FnOnce(&str) -> R) -> R {
    let needs_fold = text.bytes().any(|byte| {
        if upper {
            byte.is_ascii_lowercase()
        } else {
            byte.is_ascii_uppercase()
        }
    });
    if !needs_fold {
        return f(text);
    }
    let mut buffer = [0u8; 192];
    match buffer.get_mut(..text.len()) {
        Some(key) => {
            key.copy_from_slice(text.as_bytes());
            if upper {
                key.make_ascii_uppercase();
            } else {
                key.make_ascii_lowercase();
            }
            f(std::str::from_utf8(key).expect("ASCII case folding keeps UTF-8"))
        }
        None if upper => f(&text.to_ascii_uppercase()),
        None => f(&text.to_ascii_lowercase()),
    }
}

pub fn contains_ascii_upper(text: &str, set: &std::collections::HashSet<String>) -> bool {
    with_ascii_uppercase(text, |key| set.contains(key))
}

#[cfg(windows)]
pub fn acp_encode(text: &str) -> Vec<u8> {
    const CP_ACP: u32 = 0;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WideCharToMultiByte(
            code_page: u32,
            flags: u32,
            wide: *const u16,
            wide_len: i32,
            narrow: *mut u8,
            narrow_len: i32,
            default_char: *const u8,
            used_default_char: *mut i32,
        ) -> i32;
    }

    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return Vec::new();
    }
    let Ok(wide_len) = i32::try_from(wide.len()) else {
        return Vec::new();
    };

    unsafe {
        let narrow_len = WideCharToMultiByte(
            CP_ACP,
            0,
            wide.as_ptr(),
            wide_len,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        if narrow_len <= 0 {
            return Vec::new();
        }
        let mut narrow = vec![0u8; narrow_len as usize];
        if WideCharToMultiByte(
            CP_ACP,
            0,
            wide.as_ptr(),
            wide_len,
            narrow.as_mut_ptr(),
            narrow_len,
            std::ptr::null(),
            std::ptr::null_mut(),
        ) <= 0
        {
            return Vec::new();
        }
        narrow
    }
}

#[cfg(not(windows))]
pub fn acp_encode(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

#[cfg(windows)]
pub fn acp_decode(bytes: &[u8]) -> String {
    const CP_ACP: u32 = 0;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(
            code_page: u32,
            flags: u32,
            narrow: *const u8,
            narrow_len: i32,
            wide: *mut u16,
            wide_len: i32,
        ) -> i32;
    }
    if bytes.is_empty() {
        return String::new();
    }
    let Ok(narrow_len) = i32::try_from(bytes.len()) else {
        return String::new();
    };

    unsafe {
        let wide_len = MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            narrow_len,
            std::ptr::null_mut(),
            0,
        );
        if wide_len <= 0 {
            return String::new();
        }
        let mut wide = vec![0u16; wide_len as usize];
        if MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            narrow_len,
            wide.as_mut_ptr(),
            wide_len,
        ) <= 0
        {
            return String::new();
        }
        String::from_utf16_lossy(&wide)
    }
}

#[cfg(not(windows))]
pub fn acp_decode(bytes: &[u8]) -> String {
    decode_widened_utf8(&widen_bytes(bytes)).into_owned()
}

#[cfg(windows)]
pub fn acp_round_trip(text: &str) -> String {
    acp_decode(&acp_encode(text))
}

#[cfg(not(windows))]
pub fn acp_round_trip(text: &str) -> String {
    text.to_string()
}

pub fn narrow_utf16_c_string(units: impl IntoIterator<Item = u16>) -> Vec<u8> {
    units
        .into_iter()
        .take(0x3ff)
        .map(|unit| unit as u8)
        .take_while(|byte| *byte != 0)
        .collect()
}

pub fn crt_strcmpi(left: &str, right: &str) -> std::cmp::Ordering {
    let fold = |c: char| (c as u32 as u8).to_ascii_lowercase();
    left.chars().map(fold).cmp(right.chars().map(fold))
}

fn wide_ascii_lower(unit: u16) -> u16 {
    if (0x41..0x5B).contains(&unit) {
        unit + 0x20
    } else {
        unit
    }
}

pub fn wcs_eq_ignore_case(left: &[u16], right: &[u16]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| wide_ascii_lower(*a) == wide_ascii_lower(*b))
}

pub fn wcs_starts_with_ignore_case(text: &[u16], prefix: &[u16]) -> bool {
    text.len() >= prefix.len() && wcs_eq_ignore_case(&text[..prefix.len()], prefix)
}

pub fn wcstrim(units: &[u16]) -> &[u16] {
    let lead = units.iter().take_while(|unit| **unit <= 0x20).count();
    let kept = &units[lead..];
    let trimmed = kept
        .iter()
        .rposition(|unit| *unit > 0x20)
        .map_or(0, |i| i + 1);
    let end = if lead == 0 || lead > kept.len() {
        trimmed
    } else {
        trimmed.max(lead)
    };
    &kept[..end]
}

fn crt_wcstoxl(units: &[u16], mut base: u32, unsigned: bool) -> u32 {
    let unit_at = |index: usize| units.get(index).copied().unwrap_or(0);
    let mut index = 0;
    while matches!(unit_at(index), 0x09..=0x0D | 0x20) {
        index += 1;
    }
    let negative = unit_at(index) == u16::from(b'-');
    if negative || unit_at(index) == u16::from(b'+') {
        index += 1;
    }
    if base == 1 || base > 36 {
        return 0;
    }
    let hex_prefix = unit_at(index) == u16::from(b'0') && matches!(unit_at(index + 1), 0x58 | 0x78);
    if base == 0 {
        base = if unit_at(index) != u16::from(b'0') {
            10
        } else if hex_prefix {
            16
        } else {
            8
        };
    }
    if base == 16 && hex_prefix {
        index += 2;
    }
    let mut value: u32 = 0;
    let mut overflow = false;
    while let Some(digit) = char::from_u32(u32::from(unit_at(index)))
        .and_then(|c| c.to_digit(36))
        .filter(|digit| *digit < base)
    {
        match value.checked_mul(base).and_then(|v| v.checked_add(digit)) {
            Some(next) => value = next,
            None => overflow = true,
        }
        index += 1;
    }
    let limit = if negative { 0x8000_0000 } else { 0x7FFF_FFFF };
    if overflow || (!unsigned && value > limit) {
        return if unsigned {
            u32::MAX
        } else if negative {
            0x8000_0000
        } else {
            0x7FFF_FFFF
        };
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}

pub fn crt_wcstol(units: &[u16], base: u32) -> i32 {
    crt_wcstoxl(units, base, false) as i32
}

pub fn crt_wcstoul(units: &[u16], base: u32) -> u32 {
    crt_wcstoxl(units, base, true)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn wcstrim_stops_its_trailing_pass_at_the_old_first_kept_index() {
        let trim = |text: &str| String::from_utf16(wcstrim(&wide(text))).unwrap();
        assert_eq!(trim(" a b \t"), "a b");

        assert_eq!(trim("  a "), "a ");

        assert_eq!(trim("   ab    "), "ab ");
        assert_eq!(trim("    "), "");
    }

    #[test]
    fn wcstol_reads_the_base_prefix_sign_and_overflow_as_the_crt() {
        assert_eq!(crt_wcstol(&wide(" \t-12x"), 10), -12);
        assert_eq!(crt_wcstol(&wide("0x1F"), 0), 31);
        assert_eq!(crt_wcstol(&wide("017"), 0), 15);
        assert_eq!(crt_wcstol(&wide("99999999999"), 10), i32::MAX);
        assert_eq!(crt_wcstol(&wide("-2147483648"), 10), i32::MIN);
        assert_eq!(crt_wcstoul(&wide("-1"), 10), u32::MAX);
        assert_eq!(crt_wcstoul(&wide("x"), 10), 0);
    }

    #[test]
    fn only_valid_utf8_is_decoded_from_widened_text() {

        for bytes in [
            &b"D\xE9fense"[..],
            &b"\xB4\xF3\xCF\xC9"[..],
            &b"Francais\xE9"[..],
        ] {
            let widened = widen_bytes(bytes);
            assert_eq!(decode_widened_utf8(&widened), widened);
        }
    }

    #[test]
    fn ascii_uppercase_fold_matches_the_heap_answer_on_both_sides_of_the_buffer() {
        let long = "r".repeat(65);
        for text in ["Americans", "\u{e9}t\u{e9}", &long[..64], long.as_str()] {
            assert_eq!(
                with_ascii_uppercase(text, str::to_owned),
                text.to_ascii_uppercase()
            );
        }
    }

    #[test]
    fn ascii_uppercase_borrows_names_that_need_no_folding() {
        let long = "T".repeat(65);
        for text in ["TREE01", long.as_str()] {
            with_ascii_uppercase(text, |key| assert!(std::ptr::eq(key, text)));
        }
    }

    #[test]
    fn ascii_lowercase_fold_matches_the_heap_answer() {
        let long = "R".repeat(65);
        for text in ["Americans", "\u{c9}TE", &long[..64], long.as_str()] {
            assert_eq!(
                with_ascii_lowercase(text, str::to_owned),
                text.to_ascii_lowercase()
            );
        }
        with_ascii_lowercase("already", |key| assert!(std::ptr::eq(key, "already")));
    }
}
