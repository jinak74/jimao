#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Foundation {
    Stock(u8),
    Custom(Box<CustomFoundation>),

    InvalidCustom,
}

impl std::hash::Hash for Foundation {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Stock(id) => id.hash(state),
            Self::Custom(custom) => {
                std::mem::discriminant(self).hash(state);
                custom.hash(state);
            }
            Self::InvalidCustom => std::mem::discriminant(self).hash(state),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CustomFoundation {
    width: i32,
    height: i32,
    cells: Vec<(i16, i16)>,
    outline: Vec<(i16, i16)>,
}

impl Default for Foundation {
    fn default() -> Self {
        Self::Stock(DEFAULT_FOUNDATION_ID)
    }
}

impl From<&str> for Foundation {
    fn from(value: &str) -> Self {
        Self::Stock(foundation_id(value))
    }
}

impl From<String> for Foundation {
    fn from(value: String) -> Self {
        Self::from(value.as_str())
    }
}

impl std::fmt::Display for Foundation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl PartialEq<&str> for Foundation {
    fn eq(&self, other: &&str) -> bool {
        self.name() == *other
    }
}

impl Foundation {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Stock(id) => FOUNDATION_TABLE[usize::from(*id)].name,
            Self::Custom(_) => "Custom",
            Self::InvalidCustom => "Custom",
        }
    }

    pub(crate) fn selector(&self) -> u8 {
        match self {
            Self::Stock(id) => *id,
            Self::Custom(_) => 127,
            Self::InvalidCustom => 127,
        }
    }

    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Stock(id) => usize::from(*id) < FOUNDATION_TABLE.len(),
            Self::Custom(custom) => {
                u16::try_from(custom.width).is_ok()
                    && u16::try_from(custom.height).is_ok()
                    && custom.width.checked_mul(custom.height).is_some()
                    && custom.outline.len() >= 11
                    && custom.outline.last() == Some(&(0x7fff, 0x7fff))
                    && custom.cells.windows(2).all(|pair| pair[0] < pair[1])
                    && !custom.cells.contains(&(0x7fff, 0x7fff))
            }
            Self::InvalidCustom => false,
        }
    }

    pub fn dimensions(&self) -> (u16, u16) {
        match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                (def.width, def.height)
            }
            Self::Custom(custom) => (
                u16::try_from(custom.width).expect("validated custom foundation width"),
                u16::try_from(custom.height).expect("validated custom foundation height"),
            ),
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        }
    }

    pub fn dimensions_leptons(&self) -> [i32; 2] {
        let (width, height) = self.dimensions();
        [i32::from(width) << 8, i32::from(height) << 8]
    }

    pub fn height_with_bib(&self, include_bib: bool, bib: bool) -> i32 {
        i32::from(self.dimensions().1) + i32::from(include_bib && bib)
    }

    pub fn cell_offsets(&self) -> impl Iterator<Item = (i16, i16)> + '_ {
        let (rectangle, listed): (Option<(u16, u16)>, &[(i16, i16)]) = match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                if def.id == REFINERY_FOUNDATION_ID {
                    (None, &REFINERY_CELL_OFFSETS)
                } else {
                    (Some((def.width, def.height)), &[])
                }
            }
            Self::Custom(custom) => (None, &custom.cells),
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        };
        rectangle
            .into_iter()
            .flat_map(|(width, height)| {
                (0..height).flat_map(move |dy| (0..width).map(move |dx| (dx as i16, dy as i16)))
            })
            .chain(listed.iter().copied())
    }

    pub fn contains_cell_offset(&self, offset: (i16, i16)) -> bool {
        match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                if def.id == REFINERY_FOUNDATION_ID {
                    REFINERY_CELL_OFFSETS.contains(&offset)
                } else {
                    let (dx, dy) = offset;
                    (0..i32::from(def.width)).contains(&i32::from(dx))
                        && (0..i32::from(def.height)).contains(&i32::from(dy))
                }
            }
            Self::Custom(custom) => custom.cells.binary_search(&offset).is_ok(),
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        }
    }

    pub(crate) fn custom_outline(&self) -> Option<&[(i16, i16)]> {
        match self {
            Self::Custom(custom) => Some(&custom.outline),
            _ => None,
        }
    }

    pub fn cell_bounds(&self) -> (i16, i16, i16, i16) {
        match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                if def.width == 0 || def.height == 0 {
                    (0, 0, 0, 0)
                } else {
                    (
                        0,
                        0,
                        i16::try_from(def.width - 1).unwrap_or(i16::MAX),
                        i16::try_from(def.height - 1).unwrap_or(i16::MAX),
                    )
                }
            }
            Self::Custom(custom) => {
                let mut bounds = None;
                for &(x, y) in &custom.cells {
                    let (min_x, min_y, max_x, max_y) = bounds.unwrap_or((512, 512, -512, -512));
                    bounds = Some((min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)));
                }
                bounds.unwrap_or((0, 0, 0, 0))
            }
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        }
    }

    pub fn placement_origin_at_cursor(&self, cursor: (u16, u16)) -> (u16, u16) {
        let (min_x, min_y, max_x, max_y) = self.cell_bounds();
        let offset = |min: i16, max: i16| {

            let span = (i32::from(max) - i32::from(min) + 1).max(1) as i16;
            span.wrapping_sub(1).wrapping_neg() / 2
        };
        (
            cursor.0.wrapping_add_signed(offset(min_x, max_x)),
            cursor.1.wrapping_add_signed(offset(min_y, max_y)),
        )
    }

    pub(crate) fn read_stock_pass(
        &mut self,
        image: &str,
        type_id: &str,
        mut read: impl FnMut(&str, u8) -> u8,
    ) {
        match self {
            Self::Stock(id) => *id = read_building_foundation(*id, image, type_id, &mut read),
            _ => {}
        }
    }

    pub(crate) fn read_custom_pass(&mut self, art: &crate::rules::ini_parser::IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if matches!(self, Self::Custom(_) | Self::InvalidCustom)
            || !art
                .read_string("Foundation", "", 0x800)
                .eq_ignore_ascii_case("Custom")
        {
            return;
        }
        let width = art.read_int("Foundation.X", 0);
        let height = art.read_int("Foundation.Y", 0);
        let outline_len = art.read_int("FoundationOutline.Length", 0).max(10);

        if u16::try_from(width).is_err()
            || u16::try_from(height).is_err()
            || width.checked_mul(height).is_none()
            || outline_len > 1_048_576
        {
            *self = Self::InvalidCustom;
            return;
        }
        let mut cells = Vec::new();

        if u16::try_from(width).is_ok() && u16::try_from(height).is_ok() {
            for i in 0..width.checked_mul(height).unwrap_or(0) {
                let present = with_numbered_ini_key("Foundation.", i, |key| {
                    art.read_int_fields_present(key, 0x800, [0, 0])
                });
                let Some([x, y]) = present else {
                    break;
                };
                cells.push((x as i16, y as i16));
            }
        }
        cells.sort_unstable();
        cells.dedup();
        cells.truncate(
            cells
                .iter()
                .position(|&p| p == (0x7fff, 0x7fff))
                .unwrap_or(cells.len()),
        );
        let mut outline = Vec::with_capacity(outline_len as usize);
        for i in 0..outline_len {
            let pair = with_numbered_ini_key("FoundationOutline.", i, |key| {
                art.read_int_fields_present(key, 0x800, [0, 0])
            })
            .map_or((0x7fff, 0x7fff), |[x, y]| (x as i16, y as i16));
            outline.push(pair);
        }
        outline.push((0x7fff, 0x7fff));
        *self = Self::Custom(Box::new(CustomFoundation {
            width,
            height,
            cells,
            outline,
        }));
    }
}

fn with_numbered_ini_key<R>(prefix: &str, index: i32, f: impl FnOnce(&str) -> R) -> R {
    let mut digits = [0u8; 16];
    let rendered = render_i32(index, &mut digits);
    let prefix_bytes = prefix.as_bytes();
    let mut buf = [0u8; 40];
    let len = prefix_bytes.len() + rendered.len();
    if prefix_bytes.len() > buf.len() || len > buf.len() {
        return f(&format!("{prefix}{index}"));
    }
    buf[..prefix_bytes.len()].copy_from_slice(prefix_bytes);
    buf[prefix_bytes.len()..len].copy_from_slice(rendered);
    match std::str::from_utf8(&buf[..len]) {
        Ok(key) => f(key),
        Err(_) => f(&format!("{prefix}{index}")),
    }
}

fn render_i32(value: i32, buf: &mut [u8; 16]) -> &[u8] {
    if value == i32::MIN {
        let text = b"-2147483648";
        buf[..text.len()].copy_from_slice(text);
        return &buf[..text.len()];
    }
    let negative = value < 0;
    let mut magnitude = value.unsigned_abs();
    let mut end = buf.len();
    loop {
        end -= 1;
        buf[end] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
        if magnitude == 0 {
            break;
        }
    }
    if negative {
        end -= 1;
        buf[end] = b'-';
    }
    &buf[end..]
}

#[cfg(all(test, any(tests_rules_a_n, tests_sim_world_c_o, tests_sim_world_t_z)))]
#[path = "foundation_custom_tests.rs"]
pub(crate) mod custom_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoundationDef {
    pub id: u8,
    pub name: &'static str,
    pub width: u16,
    pub height: u16,
}

pub const DEFAULT_FOUNDATION_ID: u8 = 0;

pub const FOUNDATION_TABLE: [FoundationDef; 22] = [
    FoundationDef {
        id: 0,
        name: "1x1",
        width: 1,
        height: 1,
    },
    FoundationDef {
        id: 1,
        name: "2x1",
        width: 2,
        height: 1,
    },
    FoundationDef {
        id: 2,
        name: "1x2",
        width: 1,
        height: 2,
    },
    FoundationDef {
        id: 3,
        name: "2x2",
        width: 2,
        height: 2,
    },
    FoundationDef {
        id: 4,
        name: "2x3",
        width: 2,
        height: 3,
    },
    FoundationDef {
        id: 5,
        name: "3x2",
        width: 3,
        height: 2,
    },
    FoundationDef {
        id: 6,
        name: "3x3",
        width: 3,
        height: 3,
    },
    FoundationDef {
        id: 7,
        name: "3x5",
        width: 3,
        height: 5,
    },
    FoundationDef {
        id: 8,
        name: "4x2",
        width: 4,
        height: 2,
    },
    FoundationDef {
        id: 9,
        name: "3x3Refinery",
        width: 3,
        height: 3,
    },
    FoundationDef {
        id: 10,
        name: "1x3",
        width: 1,
        height: 3,
    },
    FoundationDef {
        id: 11,
        name: "3x1",
        width: 3,
        height: 1,
    },
    FoundationDef {
        id: 12,
        name: "4x3",
        width: 4,
        height: 3,
    },
    FoundationDef {
        id: 13,
        name: "1x4",
        width: 1,
        height: 4,
    },
    FoundationDef {
        id: 14,
        name: "1x5",
        width: 1,
        height: 5,
    },
    FoundationDef {
        id: 15,
        name: "2x6",
        width: 2,
        height: 6,
    },
    FoundationDef {
        id: 16,
        name: "2x5",
        width: 2,
        height: 5,
    },
    FoundationDef {
        id: 17,
        name: "5x3",
        width: 5,
        height: 3,
    },
    FoundationDef {
        id: 18,
        name: "4x4",
        width: 4,
        height: 4,
    },
    FoundationDef {
        id: 19,
        name: "3x4",
        width: 3,
        height: 4,
    },
    FoundationDef {
        id: 20,
        name: "6x4",
        width: 6,
        height: 4,
    },
    FoundationDef {
        id: 21,
        name: "0x0",
        width: 0,
        height: 0,
    },
];

pub fn foundation_def(value: &str) -> &'static FoundationDef {
    FOUNDATION_TABLE
        .iter()
        .find(|def| def.name.eq_ignore_ascii_case(value))
        .unwrap_or(&FOUNDATION_TABLE[DEFAULT_FOUNDATION_ID as usize])
}

pub(crate) fn read_foundation(section: &crate::rules::ini_parser::IniSection, current: u8) -> u8 {
    foundation_id(&section.read_string(
        "Foundation",
        FOUNDATION_TABLE[usize::from(current)].name,
        0x20,
    ))
}

pub(crate) fn read_building_foundation(
    current: u8,
    image: &str,
    type_id: &str,
    mut read: impl FnMut(&str, u8) -> u8,
) -> u8 {
    let first = read(image, current);
    let second = read(type_id, first);
    if second == DEFAULT_FOUNDATION_ID {
        first
    } else {
        second
    }
}

pub fn foundation_id(value: &str) -> u8 {
    foundation_def(value).id
}

pub fn foundation_name(value: &str) -> &'static str {
    foundation_def(value).name
}

pub fn foundation_dimensions(value: &str) -> (u16, u16) {
    Foundation::from(value).dimensions()
}

pub fn foundation_dimensions_leptons(value: &str) -> [i32; 2] {
    Foundation::from(value).dimensions_leptons()
}

pub fn placement_origin_at_cursor(value: &str, cursor: (u16, u16)) -> (u16, u16) {
    Foundation::from(value).placement_origin_at_cursor(cursor)
}

const REFINERY_FOUNDATION_ID: u8 = 9;

const REFINERY_CELL_OFFSETS: [(i16, i16); 8] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (0, 1),
    (1, 1),
    (0, 2),
    (1, 2),
    (2, 2),
];

pub fn foundation_cell_offsets(value: &str) -> Vec<(i16, i16)> {
    Foundation::from(value).cell_offsets().collect()
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn stock_way_has_no_custom_foundation_extension() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::RulesLayerStack;
        let rules = IniFile::from_str("[BuildingTypes]\n0=TEST\n[TEST]\nImage=ART\n");
        let art = IniFile::from_str(
            "[ART]\nFoundation=Custom\nFoundation.X=2\n\
            Foundation.Y=4\nFoundation.0=0,0\n",
        );
        let processed = RulesLayerStack::new(rules)
            .process_with_fixed_art(&art)
            .unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.object("TEST").unwrap().foundation,
            Foundation::default()
        );
    }

    #[test]
    fn custom_cells_are_found_whatever_order_the_art_lists_them_in() {
        use crate::rules::ini_parser::IniFile;
        let art = IniFile::from_str(
            "[ART]\nFoundation=Custom\nFoundation.X=3\nFoundation.Y=2\n\
            Foundation.0=2,1\nFoundation.1=0,0\nFoundation.2=1,0\nFoundation.3=0,0\n",
        );
        let mut foundation = Foundation::default();
        foundation.read_custom_pass(art.section_or_empty("ART"));
        let listed = [(0, 0), (1, 0), (2, 1)];
        assert_eq!(foundation.cell_offsets().collect::<Vec<_>>(), listed);
        for dx in -1..4 {
            for dy in -1..3 {
                assert_eq!(
                    foundation.contains_cell_offset((dx, dy)),
                    listed.contains(&(dx, dy)),
                    "({dx}, {dy})"
                );
            }
        }
    }

    #[test]
    fn fixed_table_is_case_insensitive() {
        assert_eq!(foundation_id("3x3refinery"), 9);
        assert_eq!(foundation_dimensions("3x3Refinery"), (3, 3));
    }

    #[test]
    fn unknown_values_fall_back_to_1x1() {
        assert_eq!(foundation_id("7x7"), 0);
        assert_eq!(foundation_dimensions("custom"), (1, 1));
    }

    #[test]
    fn gsi_04_05_hidden_foundation_offsets_match_native_special_lists() {
        assert_eq!(
            foundation_cell_offsets("3x3Refinery"),
            vec![
                (0, 0),
                (1, 0),
                (2, 0),
                (0, 1),
                (1, 1),
                (0, 2),
                (1, 2),
                (2, 2),
            ]
        );
        assert!(foundation_cell_offsets("0x0").is_empty());
        assert_eq!(
            foundation_cell_offsets("2x2"),
            vec![(0, 0), (1, 0), (0, 1), (1, 1)]
        );
    }
}
