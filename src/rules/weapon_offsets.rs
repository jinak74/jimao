use super::{flh::Flh, ini_parser::IniSection, object_type::WEAPON_SLOT_COUNT};

const ALTERNATE_FLH: [&str; 5] = [
    "AlternateFLH0",
    "AlternateFLH1",
    "AlternateFLH2",
    "AlternateFLH3",
    "AlternateFLH4",
];

fn with_weapon_key<R>(prefix: &str, number: usize, suffix: &str, f: impl FnOnce(&str) -> R) -> R {
    let mut digits = [0u8; 20];
    let rendered = render_usize(number, &mut digits);
    let prefix_bytes = prefix.as_bytes();
    let suffix_bytes = suffix.as_bytes();
    let mut buf = [0u8; 64];
    let len = prefix_bytes.len() + rendered.len() + suffix_bytes.len();
    if len > buf.len() {
        return f(&format!("{prefix}{number}{suffix}"));
    }
    buf[..prefix_bytes.len()].copy_from_slice(prefix_bytes);
    let mid = prefix_bytes.len();
    buf[mid..mid + rendered.len()].copy_from_slice(rendered);
    let tail = mid + rendered.len();
    buf[tail..len].copy_from_slice(suffix_bytes);
    match std::str::from_utf8(&buf[..len]) {
        Ok(key) => f(key),
        Err(_) => f(&format!("{prefix}{number}{suffix}")),
    }
}

fn render_usize(mut value: usize, buf: &mut [u8; 20]) -> &[u8] {
    let mut end = buf.len();
    loop {
        end -= 1;
        buf[end] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    &buf[end..]
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
struct WeaponSlotGeometry {
    flh: [i32; 3],
    barrel_length: i32,
    barrel_thickness: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct WeaponOffsets {

    base: [WeaponSlotGeometry; WEAPON_SLOT_COUNT],
    elite: [WeaponSlotGeometry; WEAPON_SLOT_COUNT],
    alternate: [[i32; 3]; 5],

    extra_base: Vec<WeaponSlotGeometry>,
    extra_elite: Vec<WeaponSlotGeometry>,

    #[serde(default)]
    crawling: [[i32; 3]; 4],
    #[serde(default)]
    elite_crawling: [[i32; 3]; 4],
}

impl WeaponOffsets {

    pub(crate) fn read_pass(&mut self, art: &IniSection, turret_count: i32, weapon_count: i32) {
        if turret_count > 0 {
            let count = usize::try_from(weapon_count).unwrap_or(0);
            let count = if crate::rules::ares_switch::ares_way() {

                let extra = count.saturating_sub(WEAPON_SLOT_COUNT);
                self.extra_base.resize(extra, WeaponSlotGeometry::default());
                self.extra_elite
                    .resize(extra, WeaponSlotGeometry::default());
                count
            } else {
                count.min(WEAPON_SLOT_COUNT)
            };
            for slot in 0..count {
                if slot < WEAPON_SLOT_COUNT {
                    Self::read_numbered(art, slot, &mut self.base[slot], &mut self.elite[slot]);
                } else {

                    Self::read_numbered(
                        art,
                        slot,
                        &mut self.extra_base[slot - WEAPON_SLOT_COUNT],
                        &mut self.extra_elite[slot - WEAPON_SLOT_COUNT],
                    );
                }
            }
        } else {

            for (slot, flh, length, thickness) in [
                (0, "PrimaryFireFLH", "PBarrelLength", "PBarrelThickness"),
                (1, "SecondaryFireFLH", "SBarrelLength", "SBarrelThickness"),
            ] {
                let record = &mut self.base[slot];
                record.flh = art.read_coord3(flh, record.flh);
                record.barrel_length = art.read_int(length, record.barrel_length);
                record.barrel_thickness = art.read_int(thickness, record.barrel_thickness);
            }
            for (slot, flh, length, thickness) in [
                (
                    0,
                    "ElitePrimaryFireFLH",
                    "ElitePBarrelLength",
                    "ElitePBarrelThickness",
                ),
                (
                    1,
                    "EliteSecondaryFireFLH",
                    "EliteSBarrelLength",
                    "EliteSBarrelThickness",
                ),
            ] {
                let record = &mut self.elite[slot];
                let base = self.base[slot];
                record.flh = art.read_coord3(flh, base.flh);
                record.barrel_length = art.read_int(length, base.barrel_length);
                record.barrel_thickness = art.read_int(thickness, base.barrel_thickness);
            }
        }

        for (port, offset) in self.alternate.iter_mut().enumerate() {
            *offset = art.read_coord3(ALTERNATE_FLH[port], self.base[0].flh);
        }
    }

    fn read_numbered(
        art: &IniSection,
        slot: usize,
        base: &mut WeaponSlotGeometry,
        elite: &mut WeaponSlotGeometry,
    ) {

        let ares = crate::rules::ares_switch::ares_way();
        let read_int = |key: &str, current| {
            if ares {
                crate::rules::ares_switch::not_ares_read(|| art.read_ares_int(key, current))
            } else {
                art.read_int(key, current)
            }
        };
        let read_coord3 = |key: &str, current| {
            if ares {
                crate::rules::ares_switch::not_ares_read(|| art.read_ares_coord3(key, current))
            } else {
                art.read_coord3(key, current)
            }
        };
        let number = slot + 1;
        base.flh = with_weapon_key("Weapon", number, "FLH", |key| read_coord3(key, base.flh));
        base.barrel_length = with_weapon_key("Weapon", number, "BarrelLength", |key| {
            read_int(key, base.barrel_length)
        });
        base.barrel_thickness = with_weapon_key("Weapon", number, "BarrelThickness", |key| {
            read_int(key, base.barrel_thickness)
        });
        elite.flh =
            with_weapon_key("EliteWeapon", number, "FLH", |key| read_coord3(key, base.flh));
        elite.barrel_length = with_weapon_key("EliteWeapon", number, "BarrelLength", |key| {
            read_int(key, base.barrel_length)
        });
        elite.barrel_thickness =
            with_weapon_key("EliteWeapon", number, "BarrelThickness", |key| {
                read_int(key, base.barrel_thickness)
            });
    }

    pub(crate) fn weapon(&self, index: i32, elite: bool) -> Flh {
        let Some(slot) = usize::try_from(index).ok() else {
            return Flh::default();
        };
        let coordinate = if elite {
            self.elite.get(slot)
        } else {
            self.base.get(slot)
        };
        let coordinate = coordinate.or_else(|| {
            let extra = slot.checked_sub(WEAPON_SLOT_COUNT)?;
            if elite {
                self.extra_elite.get(extra)
            } else {
                self.extra_base.get(extra)
            }
        });
        coordinate
            .map(|record| record.flh)
            .unwrap_or_default()
            .into()
    }

    pub(crate) fn read_kratos_infantry_flh(&mut self, art: &IniSection) {
        super::kratos_crawling_flh::read(art, &mut self.crawling, &mut self.elite_crawling);
    }

    pub(crate) fn kratos_crawling(&self) -> super::kratos_crawling_flh::CrawlingFlh<'_> {
        super::kratos_crawling_flh::CrawlingFlh {
            base: &self.crawling,
            elite: &self.elite_crawling,
        }
    }

    pub(crate) fn copy_support_flh(&mut self, slot: usize, elite: bool) {
        let alternate = self.alternate[usize::from(elite)];
        let slots = if elite {
            &mut self.elite
        } else {
            &mut self.base
        };
        let flh = if alternate == [0; 3] {
            slots[0].flh
        } else {
            alternate
        };
        if let Some(entry) = slots.get_mut(slot) {
            entry.flh = flh;
        }
    }

    pub(crate) fn alternate(&self, port: usize) -> Flh {
        self.alternate.get(port).copied().unwrap_or_default().into()
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
    use crate::util::save_codec;

    fn offsets<'a>(processed: &'a ProcessedRulesLayers, name: &str) -> &'a WeaponOffsets {
        processed
            .weapon_slot_states()
            .find(|(_, id, _)| *id == name)
            .unwrap()
            .2
            .offsets()
    }

    fn pair(record: WeaponSlotGeometry) -> (i32, i32) {
        (record.barrel_length, record.barrel_thickness)
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_barrels_survive_saved_type_state() {
        let Some((root, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let processed = RulesLayerStack::new(root)
            .process_with_fixed_art(&art)
            .unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&processed).unwrap()).unwrap();

        for state in [&processed, &restored] {
            for (name, expected) in [
                ("NALASR", (200, 48)),
                ("TRUCKA", (192, 0)),
                ("TRUCKB", (192, 0)),
            ] {
                let slots = state
                    .weapon_slot_states()
                    .find(|(_, id, _)| *id == name)
                    .unwrap()
                    .2;
                assert_eq!(slots.turret_count(), 0);
                assert_eq!(pair(slots.offsets().base[0]), expected, "{name} base");
                assert_eq!(pair(slots.offsets().elite[0]), expected, "{name} elite");
            }
        }
    }

    #[test]
    fn barrel_reads_follow_image_count_and_elite_defaults_across_layers() {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=T\n[T]\nImage=A\nWeaponCount=2\nPrimary=GUN\n",
        ));
        let art = IniFile::from_str(
            "[A]\nPBarrelLength=-7\nPBarrelThickness=11\nElitePBarrelLength=-9\n\
             SBarrelLength=13\nSBarrelThickness=17\nEliteSBarrelThickness=19\n\
             Weapon1BarrelLength=999\n\
             [B]\nWeapon1BarrelLength=29\nWeapon1BarrelThickness=31\nEliteWeapon1BarrelLength=37\n\
             Weapon2BarrelLength=41\nWeapon2BarrelThickness=43\nPBarrelLength=999\n\
             [C]\nWeapon1BarrelLength=-5\nweapon1barrelthickness=999\n",
        );
        let first = layers.process_with_fixed_art(&art).unwrap();
        let legacy = offsets(&first, "T");
        assert_eq!(pair(legacy.base[0]), (-7, 11));
        assert_eq!(pair(legacy.elite[0]), (-9, 11));
        assert_eq!(pair(legacy.base[1]), (13, 17));
        assert_eq!(pair(legacy.elite[1]), (13, 19));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[T]\nImage=B\nTurretCount=1\n"),
        );
        let second = layers.process_with_fixed_art(&art).unwrap();
        assert_eq!(pair(offsets(&second, "T").elite[0]), (37, 31));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nImage=C\nWeaponCount=1\nClearAllWeapons=yes\n"),
        );
        let final_state = layers.process_with_fixed_art(&art).unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&final_state).unwrap()).unwrap();
        for state in [&final_state, &restored] {
            let slots = state
                .weapon_slot_states()
                .find(|(_, id, _)| *id == "T")
                .unwrap()
                .2;
            assert!(slots.base().iter().all(Option::is_none));
            assert_eq!(pair(slots.offsets().base[0]), (-5, 31));
            assert_eq!(pair(slots.offsets().elite[0]), (-5, 31));
            assert_eq!(pair(slots.offsets().base[1]), (41, 43));
            assert_eq!(pair(slots.offsets().elite[1]), (41, 43));
            assert_eq!(pair(slots.offsets().base[2]), (0, 0));
        }
    }

    #[test]
    fn ares_extra_barrels_use_the_extension_reader_and_regrow_zeroed() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=T\n[T]\nImage=A\nTurretCount=1\nWeaponCount=19\n",
        ));
        let art = IniFile::from_str(
            "[A]\nWeapon19BarrelLength=$17\nWeapon19BarrelThickness=1Ah\n\
             [B]\nWeapon19BarrelLength=999\n",
        );
        let first = layers.process_with_fixed_art(&art).unwrap();
        let extra = offsets(&first, "T");
        assert_eq!(pair(extra.extra_base[0]), (17, 26));
        assert_eq!(pair(extra.extra_elite[0]), (17, 26));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[T]\nImage=B\nTurretCount=0\n"),
        );
        let legacy = layers.process_with_fixed_art(&art).unwrap();
        assert_eq!(pair(offsets(&legacy, "T").extra_base[0]), (17, 26));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nTurretCount=1\nWeaponCount=18\n"),
        );
        let shrunk = layers.process_with_fixed_art(&art).unwrap();
        assert!(offsets(&shrunk, "T").extra_base.is_empty());
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nImage=MISSING\nWeaponCount=19\n"),
        );
        let regrown = layers.process_with_fixed_art(&art).unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&regrown).unwrap()).unwrap();
        assert_eq!(pair(offsets(&restored, "T").extra_base[0]), (0, 0));
        assert_eq!(pair(offsets(&restored, "T").extra_elite[0]), (0, 0));
    }
}
