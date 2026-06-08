use std::sync::LazyLock;

use crate::rules::color_scheme::{
    ColorSchemeEntry, read_scheme_hsv, scheme_entry_by_name, scheme_entry_for_priority,
};
use crate::rules::ini_parser::IniFile;

pub const RETAIL_COLOR_COUNT: usize = 8;

pub const OBSERVER_PRIORITY: u8 = 8;

pub const FIRST_EXTRA_PRIORITY: u8 = OBSERVER_PRIORITY + 1;

pub const MAX_EXTRA_COLORS: usize = 22;

const LIST_SECTION: &str = "SkirmishColors";

const NAME_CAPACITY: usize = 0x40;

fn built_in() -> &'static IniFile {
    static BUILT_IN: LazyLock<IniFile> =
        LazyLock::new(|| IniFile::from_str(include_str!("skirmish_colors.ini")));
    &BUILT_IN
}

fn listed_names(ini: &IniFile) -> Option<Vec<String>> {
    let section = ini.section(LIST_SECTION)?;
    Some(
        section
            .keys()
            .filter_map(|key| section.read_name(key, NAME_CAPACITY))
            .map(str::to_owned)
            .collect(),
    )
}

fn built_in_scheme(name: &str) -> Option<ColorSchemeEntry> {
    let section = built_in().section("Colors")?;
    let key = section
        .keys()
        .find(|key| key.eq_ignore_ascii_case(name.trim()))?;
    Some(ColorSchemeEntry {
        name: key.to_string(),
        hsv: read_scheme_hsv(section, key),
    })
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct SkirmishColorMode {
    unlimited: bool,

    #[serde(default)]
    extra_entries: [u8; MAX_EXTRA_COLORS],
    #[serde(default)]
    extra_count: u8,
}

impl SkirmishColorMode {

    pub const VANILLA: Self = Self {
        unlimited: false,
        extra_entries: [0; MAX_EXTRA_COLORS],
        extra_count: 0,
    };

    pub const UNLIMITED: Self = Self {
        unlimited: true,
        ..Self::VANILLA
    };

    pub fn unlimited(self) -> bool {
        self.unlimited
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_extra_entries(entries: &[u8]) -> Self {
        let mut mode = Self::VANILLA;
        for &entry in entries {
            mode.push_extra(entry);
        }
        mode
    }

    fn push_extra(&mut self, entry: u8) {
        self.extra_entries[usize::from(self.extra_count)] = entry;
        self.extra_count += 1;
    }

    fn extras(&self) -> &[u8] {
        &self.extra_entries[..usize::from(self.extra_count)]
    }

    fn extra_entry(self, priority: i32) -> Option<usize> {
        let index = priority.checked_sub(i32::from(FIRST_EXTRA_PRIORITY))?;
        let entry = self.extras().get(usize::try_from(index).ok()?)?;
        Some(usize::from(*entry))
    }

    pub fn lobby_priorities(self) -> impl Iterator<Item = u8> + Clone {
        (0..RETAIL_COLOR_COUNT as u8)
            .chain((0..self.extra_count).map(|index| FIRST_EXTRA_PRIORITY + index))
    }

    pub fn lobby_color_count(self) -> usize {
        RETAIL_COLOR_COUNT + usize::from(self.extra_count)
    }

    pub fn is_lobby_priority(self, priority: i32) -> bool {
        (0..RETAIL_COLOR_COUNT as i32).contains(&priority) || self.extra_entry(priority).is_some()
    }

    pub fn next_lobby_priority(self, priority: i32) -> u8 {
        let mut listed = self.lobby_priorities();
        listed
            .clone()
            .skip_while(|listed| i32::from(*listed) != priority)
            .nth(1)
            .or_else(|| listed.next())
            .unwrap_or(0)
    }

    pub fn scheme_index_for_priority(self, priority: i32) -> usize {
        if self.unlimited {
            crate::rules::color_scheme::linked_color_tail(priority.wrapping_mul(2).wrapping_add(1))
        } else if let Some(entry) = self.extra_entry(priority) {
            entry * 2 + 1
        } else {
            crate::rules::color_scheme::scheme_index_for_priority(priority)
        }
    }

    pub fn entry_for_priority(self, priority: i32) -> usize {
        if self.unlimited {
            self.scheme_index_for_priority(priority) / 2
        } else if let Some(entry) = self.extra_entry(priority) {
            entry
        } else {
            scheme_entry_for_priority(priority)
        }
    }

    pub(crate) fn from_ini(ini: &IniFile, schemes: &mut Vec<ColorSchemeEntry>) -> Self {

        #[cfg(feature = "phobos")]
        {
            if ini
                .section_or_empty("General")
                .read_bool("SkirmishUnlimitedColors", false)
            {
                return Self::UNLIMITED;
            }
        }
        let names = listed_names(ini)
            .or_else(|| listed_names(built_in()))
            .unwrap_or_default();

        let mut shown: Vec<usize> = (0..RETAIL_COLOR_COUNT as i32)
            .map(scheme_entry_for_priority)
            .collect();

        let rules_hold_the_eight = shown.iter().all(|&entry| entry < schemes.len());
        let mut mode = Self::VANILLA;
        for name in names {
            if name.eq_ignore_ascii_case("none") || name.eq_ignore_ascii_case("<none>") {
                continue;
            }
            if usize::from(mode.extra_count) == MAX_EXTRA_COLORS {
                log::warn!(
                    "[{LIST_SECTION}] lists more than {MAX_EXTRA_COLORS} colours; {name} and later are ignored"
                );
                break;
            }
            let known = scheme_entry_by_name(schemes, &name);
            let entry = known.unwrap_or(schemes.len());

            let Some(entry_byte) = u8::try_from(entry)
                .ok()
                .filter(|&entry| entry != crate::rules::house_colors::NO_REMAP.0)
            else {
                log::warn!(
                    "[{LIST_SECTION}] {name}: [Colors] entry {entry} is past the last house colour"
                );
                continue;
            };
            if known.is_none() {
                let Some(scheme) = built_in_scheme(&name).filter(|_| rules_hold_the_eight) else {
                    log::warn!("[{LIST_SECTION}] names {name}, but [Colors] has no such entry");
                    continue;
                };
                schemes.push(scheme);
            }
            if shown.contains(&entry) {
                continue;
            }
            shown.push(entry);
            mode.push_extra(entry_byte);
        }
        mode
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn unlimited_mode_runs_the_native_tail_after_the_patch() {

        assert_eq!(SkirmishColorMode::VANILLA.scheme_index_for_priority(6), 17);
        assert_eq!(SkirmishColorMode::VANILLA.entry_for_priority(6), 8);

        let mode = SkirmishColorMode::UNLIMITED;
        for (index, scheme) in [
            (0, 11),
            (1, 29),
            (2, 25),
            (3, 15),
            (4, 9),
            (6, 13),
            (11, 23),
        ] {
            assert_eq!(mode.scheme_index_for_priority(index), scheme, "{index}");
            assert_eq!(mode.entry_for_priority(index), scheme / 2, "{index}");
        }

        assert_eq!(mode.entry_for_priority(-2), 0);
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn the_ini_key_defaults_off_and_needs_a_phobos_build() {

        let read = |text: &str| {
            let mut schemes: Vec<ColorSchemeEntry> = (0..15)
                .map(|index| ColorSchemeEntry {
                    name: format!("Stock{index}"),
                    hsv: [index, 200, 200],
                })
                .collect();
            SkirmishColorMode::from_ini(&IniFile::from_str(text), &mut schemes)
        };

        let default = read("[General]\n");
        assert!(!default.unlimited());
        assert_eq!(default.lobby_color_count(), 30);

        assert_eq!(
            read("[General]\nSkirmishUnlimitedColors=yes\n"),
            SkirmishColorMode::UNLIMITED
        );

        assert!(!read("[General]\nSkirmishUnlimitedColors=off\n").unlimited());
    }

    const RETAIL_EIGHT: [usize; 8] = [1, 5, 10, 14, 6, 12, 8, 7];

    #[test]
    fn retail_rules_list_thirty_colours_none_black_white_or_grey() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let mode = rules.skirmish_colors();
        let listed: Vec<u8> = mode.lobby_priorities().collect();
        assert_eq!(listed.len(), 30);
        assert_eq!(listed[..8], [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(listed[8..], (9..=30).collect::<Vec<u8>>()[..]);
        assert!(!mode.is_lobby_priority(i32::from(OBSERVER_PRIORITY)));

        let entries: Vec<usize> = listed
            .iter()
            .map(|&priority| mode.entry_for_priority(i32::from(priority)))
            .collect();
        assert_eq!(entries[..8], RETAIL_EIGHT);
        let first_extra = rules.color_schemes.len() - 22;
        assert_eq!(
            entries[8..],
            (first_extra..first_extra + 22).collect::<Vec<_>>()[..]
        );
        assert_eq!(rules.color_schemes[first_extra].name, "JimBurgundy");
        assert_eq!(mode.scheme_index_for_priority(9), first_extra * 2 + 1);

        for (index, &entry) in entries.iter().enumerate() {
            let scheme = &rules.color_schemes[entry];
            let [_, saturation, value] = scheme.hsv;
            assert!(
                saturation >= 100 && value >= 100,
                "{}: {:?}",
                scheme.name,
                scheme.hsv
            );
            assert!(
                !entries[..index].contains(&entry),
                "{} listed twice",
                scheme.name
            );
        }

        assert_eq!(mode.entry_for_priority(8), 2);
        assert_eq!(mode.scheme_index_for_priority(31), 31);
    }

    #[test]
    fn a_rules_list_replaces_the_built_in_one_and_skips_what_it_cannot_show() {
        let mut text = String::from("[Colors]\n");
        for index in 0..15 {
            text.push_str(&format!("Stock{index}={index},200,200\n"));
        }

        text.push_str(
            "Mine=10,20,30\nJimTeal=1,2,3\n\
             [SkirmishColors]\n1=Mine\n2=none\n3=NoSuchColour\n4=jimlime\n\
             5=Stock5\n6=MINE\n7=JimTeal\n",
        );
        let ini = IniFile::from_str(&text);
        let mut schemes = crate::rules::color_scheme::parse_color_schemes(&ini);
        let mode = SkirmishColorMode::from_ini(&ini, &mut schemes);

        assert_eq!(
            mode.lobby_priorities().collect::<Vec<_>>()[8..],
            [9, 10, 11]
        );
        assert_eq!(mode.entry_for_priority(9), 15);
        assert_eq!(mode.entry_for_priority(10), 17);
        assert_eq!(mode.entry_for_priority(11), 16);
        assert_eq!(schemes.len(), 18);
        assert_eq!(schemes[17].name, "JimLime");
        assert_eq!(schemes[17].hsv, [54, 255, 235]);
        assert_eq!(schemes[16].hsv, [1, 2, 3]);

        assert_eq!(mode.entry_for_priority(12), 6);

        assert_eq!(mode.next_lobby_priority(7), 9);
        assert_eq!(mode.next_lobby_priority(11), 0);
        assert_eq!(mode.next_lobby_priority(8), 0);
    }
}
