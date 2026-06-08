use crate::rules::ini_parser::{IniFile, IniSection};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorSchemeEntry {
    pub name: String,
    pub hsv: [u8; 3],
}

pub const PRIORITY_TO_SCHEME_INDEX: [usize; 9] = [3, 11, 21, 29, 13, 25, 17, 15, 5];

pub const RANDOM_PRIORITY_SCHEME_INDEX: usize = 5;

pub fn scheme_index_for_priority(priority: i32) -> usize {
    if priority == -2 {
        RANDOM_PRIORITY_SCHEME_INDEX
    } else {
        linked_color_tail(priority)
    }
}

pub fn linked_color_tail(value: i32) -> usize {
    if (0..PRIORITY_TO_SCHEME_INDEX.len() as i32).contains(&value) {
        PRIORITY_TO_SCHEME_INDEX[value as usize]
    } else {
        value.max(0) as usize
    }
}

pub fn scheme_entry_for_priority(priority: i32) -> usize {
    scheme_index_for_priority(priority) / 2
}

pub fn scheme_entry_by_name(schemes: &[ColorSchemeEntry], name: &str) -> Option<usize> {
    let want = name.trim();
    schemes
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(want))
}

pub fn scheme_hsv_by_entry(schemes: &[ColorSchemeEntry], entry: usize) -> Option<[u8; 3]> {
    schemes.get(entry).map(|s| s.hsv)
}

pub fn parse_color_schemes(ini: &IniFile) -> Vec<ColorSchemeEntry> {
    let Some(section) = ini.section("Colors") else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    section
        .keys()
        .filter_map(|key| {
            if !seen.insert(key.to_ascii_uppercase()) {
                return None;
            }
            let hsv = read_scheme_hsv(section, key);
            Some(ColorSchemeEntry {
                name: key.to_string(),
                hsv,
            })
        })
        .collect()
}

pub(crate) fn read_scheme_hsv(section: &IniSection, key: &str) -> [u8; 3] {
    section
        .read_int_fields(key, 0x40, [0; 3])
        .map(|channel| channel as u8)
}

#[cfg(any(test, feature = "test-support"))]
pub fn scheme_for_priority(
    schemes: &[ColorSchemeEntry],
    priority: i32,
) -> Option<&ColorSchemeEntry> {
    schemes.get(scheme_index_for_priority(priority) / 2)
}

pub fn hsv_to_rgb(hsv: [u8; 3]) -> [u8; 3] {
    let h = hsv[0] as u32;
    let s = hsv[1] as u32;
    let v = hsv[2] as u32;

    let f = (h * 6) % 255;
    let region = (h * 6) / 255;
    let p = ((255 - s) * v) / 255;
    let q = ((255 - (f * s) / 255) * v) / 255;
    let t = ((255 - ((255 - f) * s) / 255) * v) / 255;
    let (r, g, b) = match region {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        5 => (v, p, q),
        _ => (v, t, p),
    };
    [r as u8, g as u8, b as u8]
}

#[cfg(any(test, feature = "test-support"))]
pub fn backing_rgb_for_priority(schemes: &[ColorSchemeEntry], priority: i32) -> Option<[u8; 3]> {
    scheme_for_priority(schemes, priority).map(|scheme| hsv_to_rgb(scheme.hsv))
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    fn schemes() -> Vec<ColorSchemeEntry> {

        let raw: &[(&str, [u8; 3])] = &[
            ("LightGold", [25, 255, 255]),
            ("Gold", [43, 239, 255]),
            ("LightGrey", [0, 0, 240]),
            ("Grey", [0, 0, 131]),
            ("Red", [20, 255, 184]),
            ("DarkRed", [0, 230, 255]),
            ("Orange", [25, 230, 255]),
            ("Magenta", [221, 102, 255]),
            ("Purple", [201, 201, 189]),
            ("LightBlue", [119, 143, 255]),
            ("DarkBlue", [153, 214, 212]),
            ("NeonBlue", [185, 156, 238]),
            ("DarkSky", [131, 200, 230]),
            ("Green", [104, 241, 195]),
            ("DarkGreen", [81, 200, 210]),
        ];
        raw.iter()
            .map(|(name, hsv)| ColorSchemeEntry {
                name: name.to_string(),
                hsv: *hsv,
            })
            .collect()
    }

    #[test]
    fn priority_table_selects_the_eight_multiplayer_colors() {
        let schemes = schemes();

        let expect: &[(i32, &str)] = &[
            (0, "Gold"),
            (1, "DarkRed"),
            (2, "DarkBlue"),
            (3, "DarkGreen"),
            (4, "Orange"),
            (5, "DarkSky"),
            (6, "Purple"),
            (7, "Magenta"),
        ];
        for (priority, name) in expect {
            assert_eq!(
                scheme_for_priority(&schemes, *priority).map(|s| s.name.as_str()),
                Some(*name),
                "priority {priority}"
            );
        }

        assert_eq!(
            scheme_for_priority(&schemes, -2).map(|s| s.name.as_str()),
            Some("LightGrey")
        );
    }

    #[test]
    fn parse_color_schemes_reads_section_in_order() {
        let ini = IniFile::from_str("[Colors]\nGold=43,239,255\nDarkRed=0,230,255\n");
        let parsed = parse_color_schemes(&ini);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "Gold");
        assert_eq!(parsed[0].hsv, [43, 239, 255]);
        assert_eq!(parsed[1].hsv, [0, 230, 255]);
    }

    #[test]
    fn parse_color_schemes_find_or_create_keeps_first_identity() {
        let ini = IniFile::from_str("[Colors]\nGold=43,239,255\ngold=1,2,3\n");
        let parsed = parse_color_schemes(&ini);

        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Gold");
        assert_eq!(parsed[0].hsv, [43, 239, 255]);
    }

    #[test]
    fn empty_or_missing_colors_section_yields_no_schemes() {
        assert!(parse_color_schemes(&IniFile::from_str("[General]\nX=1\n")).is_empty());
        assert!(backing_rgb_for_priority(&[], 0).is_none());
    }

    #[test]
    fn scheme_entry_by_name_and_hsv_lookup() {
        let s = schemes();
        assert_eq!(scheme_entry_by_name(&s, "darkred"), Some(5));
        assert_eq!(scheme_entry_by_name(&s, "DarkBlue"), Some(10));
        assert_eq!(scheme_entry_by_name(&s, "Nope"), None);
        assert_eq!(scheme_hsv_by_entry(&s, 5), Some([0, 230, 255]));
    }
}
