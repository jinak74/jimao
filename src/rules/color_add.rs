use crate::rules::ini_parser::{IniFile, IniSection};

pub const COLOR_ADD_SLOT_COUNT: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct ColorAddEntry {

    pub name: Option<String>,

    pub rgb: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ColorAddTable {
    slots: [ColorAddEntry; COLOR_ADD_SLOT_COUNT],
}

impl Default for ColorAddTable {
    fn default() -> Self {

        Self {
            slots: std::array::from_fn(|_| ColorAddEntry::default()),
        }
    }
}

impl ColorAddTable {

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut table = Self::default();
        table.apply_pass(ini);
        table
    }

    pub(crate) fn apply_pass(&mut self, ini: &IniFile) {
        let Some(section) = ini.section("ColorAdd") else {
            return;
        };

        let mut scan_locals = [0; 3];
        for (slot, key) in self.slots.iter_mut().zip(section.keys()) {
            *slot = ColorAddEntry {
                name: Some(key.to_string()),
                rgb: section.read_color_rgb(key, [0; 3], Some(&mut scan_locals)),
            };
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entries(&self) -> &[ColorAddEntry; COLOR_ADD_SLOT_COUNT] {
        &self.slots
    }

    pub fn rgb565_word(&self, index: i32) -> u16 {
        let Some(entry) = usize::try_from(index).ok().and_then(|i| self.slots.get(i)) else {
            return 0;
        };
        let [r, g, b] = entry.rgb.map(u32::from);
        let word =
            (r << 11 | g << 5 | b) | (r << 11 | (g >> 1) << 6 | b) | (r << 10 | (g >> 1) << 5 | b);
        word as u16
    }

    #[cfg(feature = "phobos")]
    pub fn phobos_word(&self, index: i32) -> u16 {
        let Some(entry) = usize::try_from(index).ok().and_then(|i| self.slots.get(i)) else {
            return 0;
        };
        let [r, g, b] = entry.rgb.map(u32::from);
        (r << 11 | g << 5 | b) as u16
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ColorAddSelectors {
    laser_target_color: i32,
    iron_curtain_color: i32,
    berserk_color: i32,
    force_shield_color: i32,
}

impl ColorAddSelectors {

    pub(crate) fn read_pass(&mut self, section: &IniSection) {
        self.laser_target_color = section.read_int("LaserTargetColor", self.laser_target_color);
        self.iron_curtain_color = section.read_int("IronCurtainColor", self.iron_curtain_color);
        self.berserk_color = section.read_int("BerserkColor", self.berserk_color);
        self.force_shield_color = section.read_int("ForceShieldColor", self.force_shield_color);
    }

    pub(crate) fn laser_target_color(self) -> i32 {
        self.laser_target_color
    }
    pub(crate) fn iron_curtain_color(self) -> i32 {
        self.iron_curtain_color
    }
    pub(crate) fn berserk_color(self) -> i32 {
        self.berserk_color
    }
    pub(crate) fn force_shield_color(self) -> i32 {
        self.force_shield_color
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    fn native_ini_sections(
        sections: &serde_json::Value,
        color_add_key_order: &serde_json::Value,
    ) -> IniFile {
        let mut ini = IniFile::empty();
        for (name, entries) in sections.as_object().unwrap() {
            let mut section = IniSection::new(name.clone());
            let keys: Vec<_> = if name == "ColorAdd" {
                color_add_key_order
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|key| key.as_str().unwrap())
                    .collect()
            } else {
                entries
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect()
            };
            for key in keys {

                section.set(key, entries[key].as_str().unwrap());
            }
            ini.replace_first_section(section);
        }
        ini
    }

    fn native_ini(row: &serde_json::Value) -> IniFile {
        native_ini_sections(&row["sections"], &row["color_add_key_order"])
    }

    fn native_state(fields: &serde_json::Value) -> (ColorAddTable, ColorAddSelectors) {
        let mut table = ColorAddTable::default();
        for (slot, rgb) in table
            .slots
            .iter_mut()
            .zip(fields["color_add"].as_array().unwrap())
        {
            slot.rgb = std::array::from_fn(|i| rgb[i].as_u64().unwrap() as u8);
        }
        let indexes = &fields["selectors"];
        let read = |key: &str| indexes[key].as_i64().unwrap() as i32;
        (
            table,
            ColorAddSelectors {
                laser_target_color: read("LaserTargetColor"),
                iron_curtain_color: read("IronCurtainColor"),
                berserk_color: read("BerserkColor"),
                force_shield_color: read("ForceShieldColor"),
            },
        )
    }

    fn assert_native_state(
        table: &ColorAddTable,
        indexes: ColorAddSelectors,
        expected: &serde_json::Value,
    ) {
        let (native, native_indexes) = native_state(expected);
        assert_eq!(
            table.slots.each_ref().map(|slot| slot.rgb),
            native.slots.each_ref().map(|slot| slot.rgb)
        );
        assert_eq!(indexes, native_indexes);
    }

    fn assert_native_rules(rules: &crate::rules::ruleset::RuleSet, expected: &serde_json::Value) {
        assert_native_state(
            &rules.color_add,
            ColorAddSelectors {
                laser_target_color: rules.general.laser_target_color,
                iron_curtain_color: rules.general.iron_curtain_color,
                berserk_color: rules.general.berserk_color,
                force_shield_color: rules.general.force_shield_color,
            },
            expected,
        );
    }

    #[test]
    fn retained_color_defaults_survive_serialization_handoff() {
        use crate::rules::native_processing::RulesLayerStack;
        use crate::rules::ruleset::RuleSet;
        let root = IniFile::from_str(
            "[ColorAdd]\nA=1,2,3\nB=4,5,6\nC=7,8,9\n[AudioVisual]\nLaserTargetColor=4\nIronCurtainColor=9\nBerserkColor=4\nForceShieldColor=6\n",
        );
        let processed = RulesLayerStack::new(root).process().unwrap();
        let saved: crate::rules::native_processing::ProcessedRulesLayers =
            crate::util::save_codec::deserialize(
                &crate::util::save_codec::serialize(&processed).unwrap(),
            )
            .unwrap();
        let (_, trace) = saved.into_ini_and_native_type_construction_trace();
        let registry = trace.into_registry_state_discarding_events();
        let continued = RulesLayerStack::new(IniFile::from_str("[AudioVisual]\nberserkcolor=99\n"))
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        let rules = RuleSet::from_processed_rules(&continued).unwrap();
        assert_eq!(rules.general.berserk_color, 4);
        assert_eq!(rules.general.iron_curtain_color, 9);
        assert_eq!(rules.general.laser_target_color, 4);
        assert_eq!(rules.general.force_shield_color, 6);
        assert_eq!(rules.color_add.slots[1].rgb, [4, 5, 6]);
    }

    #[test]
    fn later_rules_color_add_replaces_prefix_and_retains_tail() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[ColorAdd]\nFirst=1,2,3\nSecond=4,5,6\nThird=7,8,9\n",
        ));

        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[ColorAdd]\nSecond=0,0,24\n"),
        );
        layers.push(RulesLayerKind::Scenario, IniFile::empty());
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(rules.color_add.slots[0].rgb, [0, 0, 24]);
        assert_eq!(rules.color_add.slots[1].rgb, [4, 5, 6]);
        assert_eq!(rules.color_add.slots[2].rgb, [7, 8, 9]);
    }
}
