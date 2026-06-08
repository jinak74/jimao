use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::assets::asset_manager::AssetManager;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;

pub const RUBBLE_BODY_FRAME: u16 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RubbleArt {

    pub shp: String,
    pub body_frame: u16,

    pub shadow_frame: u16,

    pub picture: Option<crate::rules::art_data::PictureDecl>,
}

impl Hash for RubbleArt {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.shp.hash(state);
        self.body_frame.hash(state);
    }
}

pub fn rubble_body_frame(raw_frames: i16) -> Option<u16> {

    let half = i32::from(raw_frames) / 2;
    (half > 3).then_some(RUBBLE_BODY_FRAME)
}

fn rubble_shadow_frame(raw_frames: i16) -> Option<u16> {
    rubble_body_frame(raw_frames).map(|body| (i32::from(raw_frames) / 2 + i32::from(body)) as u16)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RubbleAssetCatalog {
    art: BTreeMap<String, RubbleArt>,

    folder_files: std::collections::BTreeSet<String>,
}

impl Hash for RubbleAssetCatalog {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.art.hash(state);
    }
}

impl RubbleAssetCatalog {

    pub(crate) fn folder_files(&self) -> impl Iterator<Item = &str> {
        self.folder_files.iter().map(String::as_str)
    }

    pub(crate) fn fold_admissions(&self, state: &mut impl Hasher) {
        self.art.len().hash(state);
        for (id, art) in &self.art {
            id.hash(state);
            art.body_frame.hash(state);
        }
    }

    pub fn bind(
        rules: &RuleSet,
        asset_manager: &AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> Self {
        let mut catalog = Self::default();
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let frame_word = |bytes: &[u8]| {
            bytes
                .get(6..8)
                .map(|word| i16::from_le_bytes([word[0], word[1]]))
        };
        for object in rules
            .all_objects()
            .filter(|object| object.category == ObjectCategory::Building && object.leave_rubble)
        {
            let (shp, raw, picture) = if let Some((section, decl)) = rules
                .art()
                .resolve_declared_picture(&object.id, &object.image)
            {

                let facts = rules
                    .art()
                    .picture_header(section, decl, asset_manager, theater_name);

                let image = rules
                    .art()
                    .resolve_effective_image_id(&object.id, &object.image);
                folder.note_stand_in(
                    facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                    facts.as_ref().and_then(|facts| {
                        rubble_body_frame(i16::try_from(facts.frames).unwrap_or(i16::MAX))
                    }),
                    crate::rules::art_data::building_body_shp_candidates(
                        Some(rules.art()),
                        &object.image,
                        &image,
                        theater_ext,
                        theater_name,
                    ),
                    |bytes| frame_word(bytes).and_then(rubble_body_frame),
                    &mut catalog.folder_files,
                );
                let Some(facts) = facts else {
                    continue;
                };
                (
                    facts.file,
                    i16::try_from(facts.frames).unwrap_or(i16::MAX),
                    Some(decl.clone()),
                )
            } else {
                let image = rules
                    .art()
                    .resolve_effective_image_id(&object.id, &object.image);
                let Some((shp, data)) = crate::rules::art_data::building_body_shp_candidates(
                    Some(rules.art()),
                    &object.image,
                    &image,
                    theater_ext,
                    theater_name,
                )
                .into_iter()
                .find_map(|candidate| {
                    let data = folder.read_noting(
                        &candidate,
                        |bytes| frame_word(bytes).and_then(rubble_body_frame),
                        &mut catalog.folder_files,
                    )?;
                    Some((candidate, data))
                }) else {
                    continue;
                };
                let Some(raw) = frame_word(data) else {
                    continue;
                };
                (shp, raw, None)
            };
            let Some(body_frame) = rubble_body_frame(raw) else {
                continue;
            };
            catalog.art.insert(
                object.id.to_ascii_uppercase(),
                RubbleArt {
                    shp,
                    body_frame,
                    shadow_frame: rubble_shadow_frame(raw).expect("same own-image admission"),
                    picture,
                },
            );
        }
        catalog
    }

    pub fn art(&self, type_id: &str) -> Option<&RubbleArt> {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| self.art.get(key))
    }

    pub fn iter(&self) -> impl Iterator<Item = &RubbleArt> {
        self.art.values()
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn iter_by_type(&self) -> impl Iterator<Item = (&str, &RubbleArt)> {
        self.art.iter().map(|(id, art)| (id.as_str(), art))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_for_test(&mut self, type_id: &str, art: RubbleArt) {
        self.art.insert(type_id.to_ascii_uppercase(), art);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn rubble_needs_more_than_three_body_frames() {
        assert_eq!(rubble_body_frame(7), None, "7/2 = 3");
        assert_eq!(rubble_body_frame(8), Some(3));
        assert_eq!(rubble_body_frame(9), Some(3), "odd counts halve down");
        assert_eq!(
            rubble_body_frame(-9),
            None,
            "a negative word halves toward zero"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_leave_rubble_and_rubble_overlay_index() {
        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        for (id, leave) in [
            ("CAOUTP", true),
            ("CAWASH01", true),
            ("YAPPPT", false),
            ("GAPOWR", false),
        ] {
            assert_eq!(rules.object(id).unwrap().leave_rubble, leave, "{id}");
        }
        let registry =
            crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, Some(&art_ini));

        let rubble = 0xEF;
        assert_eq!(registry.name(rubble), Some("RUBBLE_OVERLAY"));
        assert!(registry.flags(rubble).unwrap().is_rubble);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_rubble_art_binds_from_the_theater_image() {
        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        let catalog = RubbleAssetCatalog::bind(&rules, &assets, "tem", "TEMPERATE");

        assert_eq!(
            catalog.art("CAWASH01"),
            Some(&RubbleArt {
                shp: "CGWASH01.SHP".into(),
                body_frame: RUBBLE_BODY_FRAME,
                shadow_frame: 7,
                picture: None,
            })
        );
        assert!(catalog.art("GAPOWR").is_none());
    }

    #[test]
    fn a_declared_body_picture_decides_rubble_by_its_frames() {
        let root =
            std::env::temp_dir().join(format!("jimao-rubble-picture-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut shp = vec![0_u8; 8];
        shp[6..8].copy_from_slice(&8_i16.to_le_bytes());
        for name in ["CAONE.SHP", "CGONE.SHP", "CATWO.SHP", "CGTWO.SHP"] {
            std::fs::write(root.join(name), &shp).unwrap();
        }
        let picture = |frames| crate::assets::picture_file::test_picture(4, 4, Some(frames));
        std::fs::write(root.join("one.png"), picture(8)).unwrap();
        std::fs::write(root.join("two.png"), picture(6)).unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        let ini = |text: &str| crate::rules::ini_parser::IniFile::from_str(text);
        let mut rules =
            RuleSet::from_ini(&ini("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=CAONE\n1=CATWO\n\
             [CAONE]\nLeaveRubble=yes\n[CATWO]\nLeaveRubble=yes\n"))
            .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&ini(
            "[CAONE]\nPicture=one.png\n[CATWO]\nPicture=two.png\n",
        )));
        let catalog = RubbleAssetCatalog::bind(&rules, &assets, "tem", "TEMPERATE");
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(
            catalog.art("CAONE"),
            Some(&RubbleArt {
                shp: "one.png".into(),
                body_frame: RUBBLE_BODY_FRAME,
                shadow_frame: 7,
                picture: Some(crate::rules::art_data::PictureDecl {
                    file: "one.png".into(),
                    size: None,
                }),
            })
        );
        assert!(
            catalog.art("CATWO").is_none(),
            "6/2 = 3 frames carry no rubble, though its SHP's 8 would"
        );
    }

    #[test]
    fn shadow_material_does_not_change_the_existing_simulation_config_hash() {
        let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=RUIN\n",
        ))
        .unwrap();
        let mut art = RubbleArt {
            shp: "RUIN.SHP".into(),
            body_frame: 3,
            shadow_frame: 7,
            picture: None,
        };
        rules.set_building_rubble_art_for_test("RUIN", art.clone());
        let baseline = rules.simulation_config_hash();
        art.shadow_frame = 4096;
        rules.set_building_rubble_art_for_test("RUIN", art.clone());
        assert_eq!(
            rules.simulation_config_hash(),
            baseline,
            "presentation-only binding"
        );
        art.body_frame = 0;
        rules.set_building_rubble_art_for_test("RUIN", art);
        assert_ne!(
            rules.simulation_config_hash(),
            baseline,
            "existing rubble admission/material identity remains protected"
        );
    }

}
