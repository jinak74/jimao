use std::collections::BTreeMap;

use crate::assets::asset_manager::AssetManager;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

pub const NO_BUILDUP: [i32; 3] = [0, 1, 0];

const FRAMES_PER_MINUTE: NativeF64Bits = NativeF64Bits::from_bits(0x408C_2000_0000_0000);

pub fn buildup_control(
    raw_frames: i16,
    gate_stages: Option<i32>,
    buildup_time: NativeF64Bits,
) -> [i32; 3] {

    let count = match gate_stages {
        Some(stages) => stages.wrapping_add(1),
        None => i32::from(raw_frames) / 2,
    };
    if count <= 0 {
        return [0, count, 1];
    }
    let rate = X87Chop53::load_f64(buildup_time)
        .map(|time| {
            X87Chop53::mul(
                time,
                X87Chop53::load_f64(FRAMES_PER_MINUTE).expect("900.0 is finite"),
            )
        })
        .and_then(|product| X87Chop53::div(product, X87Chop53::load_i32(count)))
        .and_then(X87Chop53::ftol_i64)

        .map_or(0, |rate| rate as i32);
    [0, count, rate]
}

pub fn ares_buildup_frames(
    raw_frames: i16,
    gate_stages: Option<i32>,
    buildup_time: NativeF64Bits,
    sell_time: NativeF64Bits,
) -> ([i32; 3], i32) {
    let count = match gate_stages {
        Some(stages) => stages.wrapping_add(1),
        None => i32::from(raw_frames) / 2,
    };
    if count < 1 {
        return ([0, count, 1], 1);
    }
    let rate = |time: NativeF64Bits| {
        X87Chop53::load_f64(time)
            .and_then(|time| X87Chop53::div(time, X87Chop53::load_i32(count)))
            .map(|per_frame| {
                X87Chop53::mul(
                    per_frame,
                    X87Chop53::load_f64(FRAMES_PER_MINUTE).expect("900.0 is finite"),
                )
            })
            .and_then(X87Chop53::ftol_i64)
            .ok()

            .and_then(|rate| i32::try_from(rate).ok())
            .unwrap_or(i32::MIN)
    };
    ([0, count, rate(buildup_time)], rate(sell_time))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildupAssetCatalog {
    controls: BTreeMap<String, [i32; 3]>,

    sell_rates: BTreeMap<String, i32>,

    folder_files: std::collections::BTreeSet<String>,
}

impl std::hash::Hash for BuildupAssetCatalog {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.controls.hash(state);
        if !self.sell_rates.is_empty() {
            self.sell_rates.hash(state);
        }
    }
}

impl BuildupAssetCatalog {

    pub fn bind(rules: &RuleSet, asset_manager: &AssetManager, theater_name: &str) -> Self {
        let mut catalog = Self::default();
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let frame_word = |bytes: &[u8]| {
            bytes
                .get(6..8)
                .map(|word| i16::from_le_bytes([word[0], word[1]]))
        };
        let buildup_time = NativeF64Bits::from_bits(rules.general.buildup_time.to_bits());
        for object in rules
            .all_objects()
            .filter(|object| object.category == ObjectCategory::Building)
        {
            let Some(art) = rules
                .art()
                .resolve_metadata_entry(&object.id, &object.image)
            else {
                continue;
            };
            let Some(buildup) = art.buildup.as_deref() else {
                continue;
            };
            let raw = if art.picture.is_some() {

                let Some((section, _)) = rules
                    .art()
                    .resolve_declared_picture(&object.id, &object.image)
                else {
                    continue;
                };
                let decl = crate::rules::art_data::PictureDecl {
                    file: format!("{buildup}.png"),
                    size: None,
                };
                let facts = rules
                    .art()
                    .picture_header(section, &decl, asset_manager, theater_name);
                let raw = facts
                    .as_ref()
                    .map(|facts| i16::try_from(facts.frames).unwrap_or(i16::MAX));

                folder.note_stand_in(
                    facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                    raw,
                    crate::rules::art_data::building_shp_names(buildup, theater_name),
                    frame_word,
                    &mut catalog.folder_files,
                );
                let Some(raw) = raw else {
                    continue;
                };
                raw
            } else {
                let Some(data) = crate::rules::art_data::building_shp_names(buildup, theater_name)
                    .iter()
                    .find_map(|candidate| {
                        folder.read_noting(candidate, frame_word, &mut catalog.folder_files)
                    })
                else {
                    continue;
                };
                let Some(raw) = frame_word(data) else {
                    continue;
                };
                raw
            };
            let gate_stages = object.gate.then_some(art.building_gate_stages);
            let control = if crate::rules::ares_switch::ares_way() {
                let (buildup, sell) = object
                    .building_type_ext()
                    .buildup_and_sell_time(buildup_time);
                let (control, sell_rate) = ares_buildup_frames(raw, gate_stages, buildup, sell);
                catalog
                    .sell_rates
                    .insert(object.id.to_ascii_uppercase(), sell_rate);
                control
            } else {
                buildup_control(raw, gate_stages, buildup_time)
            };
            catalog
                .controls
                .insert(object.id.to_ascii_uppercase(), control);
        }
        catalog
    }

    pub(crate) fn folder_files(&self) -> impl Iterator<Item = &str> {
        self.folder_files.iter().map(String::as_str)
    }

    pub fn sell_rate(&self, type_id: &str) -> i32 {
        self.sell_rates
            .get(&type_id.to_ascii_uppercase())
            .copied()
            .unwrap_or_else(|| self.control(type_id)[2])
    }

    pub fn control(&self, type_id: &str) -> [i32; 3] {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| {
            self.controls.get(key).copied().unwrap_or(NO_BUILDUP)
        })
    }

    pub fn has_buildup(&self, type_id: &str) -> bool {

        crate::util::native_string::with_ascii_uppercase(type_id, |key| {
            self.controls.contains_key(key)
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_for_test(&mut self, type_id: &str, control: [i32; 3]) {
        self.controls.insert(type_id.to_ascii_uppercase(), control);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_sell_rate_for_test(&mut self, type_id: &str, rate: i32) {
        self.sell_rates.insert(type_id.to_ascii_uppercase(), rate);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn a_buildup_is_found_by_any_case_of_its_name() {
        let long = "x".repeat(80);
        let mut catalog = BuildupAssetCatalog::default();
        catalog.insert_for_test("GaPowr", [1, 2, 3]);
        catalog.insert_for_test(&long, [4, 5, 6]);
        assert!(catalog.has_buildup("gapowr") && catalog.has_buildup("GAPOWR"));
        assert!(catalog.has_buildup(&long));
        assert!(!catalog.has_buildup("GAPILE"));
    }

    #[test]
    fn ares_buildup_frames_divide_first_and_rate_the_sale() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let default = NativeF64Bits::from_bits(0x3FA9_9999_9999_999A);
        assert_eq!(buildup_control(6, None, default), [0, 3, 15]);
        let two_minutes = NativeF64Bits::from_bits(2.0f64.to_bits());
        assert_eq!(
            ares_buildup_frames(6, None, default, two_minutes),
            ([0, 3, 14], 599)
        );
        assert_eq!(
            ares_buildup_frames(1, None, default, two_minutes),
            ([0, 0, 1], 1)
        );
    }

    #[test]
    fn a_buildup_picture_binds_as_an_shp_of_its_frame_count() {
        let root =
            std::env::temp_dir().join(format!("jimao-buildup-picture-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut shp = vec![0_u8; 8];
        shp[6..8].copy_from_slice(&12_i16.to_le_bytes());
        std::fs::write(root.join("SHPMK.SHP"), shp).unwrap();
        let picture = crate::assets::picture_file::test_picture(4, 4, Some(12));
        std::fs::write(root.join("PICMK.png"), &picture).unwrap();
        std::fs::write(root.join("PICBLD.png"), &picture).unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        let ini = |text: &str| crate::rules::ini_parser::IniFile::from_str(text);
        let mut rules =
            RuleSet::from_ini(&ini("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=SHPBLD\n1=PICBLD\n2=LOSTBLD\n"))
            .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&ini(
            "[SHPBLD]\nBuildup=SHPMK\n\
             [PICBLD]\nPicture=PICBLD.png\nBuildup=PICMK\n\
             [LOSTBLD]\nPicture=PICBLD.png\nBuildup=SHPMK\n",
        )));
        let catalog = BuildupAssetCatalog::bind(&rules, &assets, "TEMPERATE");
        let _ = std::fs::remove_dir_all(&root);

        assert!(catalog.has_buildup("SHPBLD"));
        assert_eq!(catalog.control("SHPBLD")[1], 6, "12 frames, shadows halved");
        assert!(catalog.has_buildup("PICBLD"), "it can be sold");
        assert_eq!(catalog.control("PICBLD"), catalog.control("SHPBLD"));
        assert!(
            !catalog.has_buildup("LOSTBLD"),
            "SHPMK.png is missing; SHPMK.SHP is never opened"
        );
    }

    #[test]
    fn buildup_names_take_the_theater_letter_then_the_generic_one() {
        assert_eq!(
            crate::rules::art_data::building_shp_names("YAREFNMK", "TEMPERATE"),
            ["YTREFNMK.SHP".to_string(), "YGREFNMK.SHP".to_string()]
        );
        assert_eq!(
            crate::rules::art_data::building_shp_names("gacnstmk", "SNOW"),
            ["GACNSTMK.SHP".to_string(), "GGCNSTMK.SHP".to_string()]
        );

        assert_eq!(
            crate::rules::art_data::building_shp_names("NXPOWRMK", "TEMPERATE"),
            ["NXPOWRMK.SHP".to_string(), "NGPOWRMK.SHP".to_string()]
        );

        assert_eq!(
            crate::rules::art_data::building_shp_names("GTCNSTMK", "NONE"),
            ["GTCNSTMK.SHP".to_string(), "GGCNSTMK.SHP".to_string()]
        );
    }
}
