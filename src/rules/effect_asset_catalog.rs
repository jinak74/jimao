use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use crate::assets::asset_manager::AssetManager;
use crate::assets::shp_file::ShpFile;
use crate::rules::art_data;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EffectAssetFrameCounts {
    raw: u16,
    available: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectAssetCatalog {
    entries: BTreeMap<String, EffectAssetFrameCounts>,

    extra_building_palette_names: BTreeSet<String>,

    overlay_pictures: BTreeMap<u8, OverlayPicture>,

    overlay_admission: BTreeSet<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OverlayPicture {

    loaded: bool,

    places: bool,

    file: Option<String>,
}

impl Hash for EffectAssetCatalog {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.entries.hash(state);
        self.extra_building_palette_names.hash(state);
        let mut facts = self
            .overlay_pictures
            .iter()
            .filter(|(_, picture)| picture.places)
            .peekable();
        if facts.peek().is_some() {
            b"overlay-picture-admission-v1".hash(state);
            for (id, picture) in facts {
                id.hash(state);
                picture.loaded.hash(state);
            }
        }
    }
}

impl EffectAssetCatalog {

    pub fn bind(
        rules: &RuleSet,
        asset_manager: &AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> Self {
        let requests: BTreeSet<_> = rules
            .all_objects()
            .filter_map(|object| object.custom_palette_name())
            .collect();
        let mut catalog = Self::default();
        for name in requests {
            if rules
                .load_extra_building_palette(asset_manager, theater_ext, Some(name))
                .is_some()
            {
                catalog.extra_building_palette_names.insert(name.to_owned());
            }
        }

        for name in authoritative_effect_roots(rules) {

            let raw = if let Some((section, decl)) = rules.art().resolve_declared_picture(&name, "")
            {
                let Some(raw) = rules
                    .art()
                    .picture_header(section, decl, asset_manager, theater_name)
                    .and_then(|facts| u16::try_from(facts.frames).ok())
                else {
                    continue;
                };
                raw
            } else {
                let image_id = rules.art().resolve_effective_image_id(&name, &name);
                let candidates = art_data::effect_shp_candidates(
                    crate::rules::art_data::EffectImageKind::Particle,
                    Some(rules.art()),
                    &name,
                    &image_id,
                    theater_ext,
                    theater_name,
                );
                let Some((file_name, data)) = candidates.iter().find_map(|candidate| {
                    asset_manager
                        .get_ref(candidate)
                        .map(|data| (candidate, data))
                }) else {
                    log::warn!(
                        "Authoritative effect asset [{name}] is missing; consumers will use their fallback"
                    );
                    continue;
                };
                match ShpFile::frame_count_from_bytes(data) {
                    Ok(count) => count,
                    Err(error) => {
                        log::warn!(
                            "Authoritative effect asset [{name}] ({file_name}) has an invalid SHP header: {error}; consumers will use their fallback"
                        );
                        continue;
                    }
                }
            };
            let scheduler_owned = rules.art().scheduler_anim_types().contains(&name);
            let shadow = rules
                .art()
                .anim_runtime_config(&name)
                .is_some_and(|config| config.shadow);
            let available = available_effect_anim_frame_count(raw, scheduler_owned, shadow);
            catalog.insert(name, raw, available);
        }

        let overlays = rules.overlay_registry();
        if rules.art().declares_any_picture() {
            let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
            for id in 0..overlays.len().min(256) {
                let id = id as u8;
                let Some(name) = overlays.name(id) else {
                    continue;
                };
                let Some((section, decl)) = overlays.declared_picture(name, rules.art()) else {
                    continue;
                };
                let facts = rules
                    .art()
                    .picture_header(section, decl, asset_manager, theater_name);
                let loaded = facts.is_some();
                let places = overlays
                    .flags(id)
                    .is_some_and(|flags| flags.cell_anim.is_none());
                let mut file = BTreeSet::new();

                if places {
                    folder.note_stand_in(
                        facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                        loaded.then_some(()),
                        overlays.shp_candidates(name, theater_ext, theater_name),
                        |bytes| ShpFile::from_bytes(bytes).ok().map(drop),
                        &mut file,
                    );
                }
                catalog.overlay_pictures.insert(
                    id,
                    OverlayPicture {
                        loaded,
                        places,
                        file: file.pop_first(),
                    },
                );
            }
        }

        let admission = (0..overlays.len().min(256))
            .map(|id| id as u8)
            .filter(|&id| {
                overlays
                    .flags(id)
                    .is_some_and(|flags| flags.cell_anim.is_none())
                    && overlay_admitted(
                        overlays,
                        &catalog,
                        asset_manager,
                        id,
                        theater_ext,
                        theater_name,
                    )
            })
            .collect();
        catalog.overlay_admission = admission;
        catalog
    }

    pub(crate) fn fold_overlay_admission<H: Hasher>(&self, state: &mut H) {
        b"overlay-admission-v1".hash(state);
        self.overlay_admission.hash(state);
    }

    pub(crate) fn authored_overlay_admission(&self) -> &BTreeSet<u8> {
        &self.overlay_admission
    }

    pub(crate) fn overlay_picture_files(&self) -> impl Iterator<Item = &str> {
        self.overlay_pictures
            .values()
            .filter_map(|picture| picture.file.as_deref())
    }

    pub(crate) fn loaded_extra_building_palette_name(&self, name: &str) -> Option<&str> {
        self.extra_building_palette_names
            .get(name)
            .map(String::as_str)
    }

    #[cfg(test)]
    fn effect_frame_count(&self, name: &str) -> Option<u16> {
        self.entry(name).map(|counts| counts.available)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn raw_frame_count(&self, name: &str) -> Option<u16> {
        self.entry(name).map(|counts| counts.raw)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn iter(&self) -> impl Iterator<Item = (&str, EffectAssetFrameCounts)> {
        self.entries
            .iter()
            .map(|(name, counts)| (name.as_str(), *counts))
    }

    #[cfg(any(test, feature = "test-support"))]
    fn entry(&self, name: &str) -> Option<&EffectAssetFrameCounts> {
        canonical_asset_id(name).and_then(|name| self.entries.get(&name))
    }

    fn insert(&mut self, name: String, raw: u16, available: u16) {
        let Some(name) = canonical_owned_asset_id(name) else {
            return;
        };
        self.entries
            .insert(name, EffectAssetFrameCounts { raw, available });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, name: &str, raw: u16, available: u16) {
        self.insert(name.to_string(), raw, available);
    }
}

pub fn available_effect_anim_frame_count(
    raw_count: u16,
    scheduler_owned: bool,
    shadow: bool,
) -> u16 {
    if scheduler_owned || !shadow {
        return raw_count;
    }

    let body_count = raw_count / 2;
    if body_count > 0 {
        body_count
    } else {
        raw_count
    }
}

pub(crate) const CLIFF_COLLAPSE_ANIMS: [&str; 3] = ["XGRYMED1", "XGRYMED2", "XGRYSML1"];

pub(crate) const AIRCRAFT_SMOKE_ANIM: &str = "SGRYSMK1";

pub(crate) const ROCKET_TAKEOFF_ANIM: &str = "V3TAKOFF";
pub(crate) const ROCKET_TRAIL_ANIM: &str = "V3TRAIL";

pub(crate) const NUKE_BALL_ANIM: &str = "NUKEBALL";

pub(crate) const PSI_WARNING_ANIM: &str = "PSIWARN";

pub(crate) const SQUID_GRAPPLE_ANIM: &str = "SQDG";

pub fn anim_class_roots(rules: &RuleSet) -> Vec<String> {
    let mut roots = BTreeSet::new();
    let mut insert = |name: &str| {

        if !name.is_empty() {
            roots.insert(name.to_ascii_uppercase());
        }
    };

    let ares_way = crate::rules::ares_switch::ares_way();

    if ares_way {
        for sw in rules.super_weapons.values() {
            if let Some(Some(animation)) = &sw.presentation.animation {
                insert(animation);
            }
        }
    }
    for warhead in rules.warheads_iter() {
        for name in &warhead.anim_list {
            insert(name);
        }

        if ares_way && let Some(name) = warhead.ares_rules().and_then(|emp| emp.sparkles()) {
            insert(name);
        }

        if ares_way
            && let Some(name) = warhead
                .ares_rules()
                .and_then(|wh| wh.attach_effect().animation())
        {
            insert(name);
        }

        if ares_way
            && let Some(name) = warhead
                .ares_combat()
                .and_then(|combat| combat.inf_death_anim())
        {
            insert(name);
        }
    }

    if ares_way {
        for object in rules.all_objects() {
            if let Some(Some(name)) = object.emp_rules().and_then(|emp| emp.sparkles()) {
                insert(name);
            }

            if let Some(name) = object
                .self_attach_effect()
                .and_then(|effect| effect.animation())
            {
                insert(name);
            }
        }
        if let Some(name) = rules.emp_sparkles() {
            insert(name);
        }
    }

    for weapon in rules.weapons_iter() {
        for name in weapon
            .anim
            .iter()
            .chain(&weapon.occupant_anim)
            .chain(&weapon.assault_anim)
        {
            insert(name);
        }
    }

    for projectile in rules.projectiles_iter() {
        if let Some(name) = projectile.trailer.as_deref() {
            insert(name);
        }
    }

    for object in rules.all_objects() {
        if let Some(name) = object.aircraft_trailer().animation() {
            insert(name);
        }
    }
    for name in rules.general.infantry_death_anims.iter().flatten() {
        insert(name);
    }

    for object in rules.all_objects() {
        for name in object
            .explosion_anims
            .iter()
            .chain(&object.destroy_anims)
            .chain(&object.debris_anims)
            .chain(&object.deploying_anim)
            .chain(&object.dead_bodies)
        {
            insert(name);
        }
    }

    for name in &rules.general.dead_bodies {
        insert(name);
    }

    for name in &rules.general.on_fire {
        insert(name);
    }
    for name in &rules.general.metallic_debris {
        insert(name);
    }

    for tiberium in rules.tiberium_types.types() {
        for name in tiberium.debris() {
            insert(name);
        }
    }

    if let Some(name) = rules.general.barrel_explode.as_deref() {
        insert(name);
    }
    for kind in rules.voxel_anim_types_iter() {
        for name in kind.expire_anim.iter().chain(&kind.bounce_anim) {
            insert(name);
        }
    }

    if rules.anim_type_names.contains("FIRE3") {
        insert("FIRE3");
    }

    insert(&rules.general.wake.name);
    for name in &rules.combat_damage.splash_list {
        insert(name);
    }

    insert(&rules.general.weather_con_bolt_explosion);

    insert(&rules.general.weapon_nullify_anim);

    if let Some(name) = rules.general.parachute_shp.as_deref() {
        insert(name);
    }

    if rules.npatch()
        && let Some(name) = rules.general.vehicle_parachute.as_deref()
    {
        insert(name);
    }

    if rules.ares() {
        for name in rules.parachute_animations() {
            insert(name);
        }
    }

    if let Some(name) = rules.general.behind.as_deref() {
        insert(name);
    }

    insert(&rules.general.warp_out.name);

    insert(&rules.general.warp_away.name);
    insert(&rules.general.chrono_sparkle1.name);

    insert(&rules.general.move_flash.name);

    insert(&rules.general.iron_curtain_invoke_anim);
    insert(&rules.general.force_shield_invoke_anim);
    insert(&rules.general.ion_blast_anim);
    insert(&rules.general.ion_beam_anim);

    insert(&rules.general.chrono_placement_anim);
    insert(&rules.general.chrono_blast_anim);
    insert(&rules.general.chrono_blast_dest_anim);

    insert(&rules.general.dominator_first_anim);
    insert(&rules.general.dominator_second_anim);

    if let Some(name) = rules.combat_damage.drain_animation_type.as_deref() {
        insert(name);
    }

    for name in [
        &rules.mind_control.controlled_anim,
        &rules.mind_control.perma_controlled_anim,
    ]
    .into_iter()
    .flatten()
    {
        insert(name);
    }

    for name in rules
        .general
        .weather_con_clouds
        .iter()
        .chain(&rules.general.weather_con_bolts)
    {
        insert(name);
    }

    for name in &rules.bridge_rules.explosions {
        insert(name);
    }

    if let Some(name) = rules.general.ore_twinkle.as_deref() {
        insert(name);
    }

    for &index in rules.powerups.animation_indices() {
        if let Some(name) = rules.anim_type_runtime_key_by_index(index) {
            insert(&name);
        }
    }

    for name in CLIFF_COLLAPSE_ANIMS {
        insert(name);
    }

    insert(AIRCRAFT_SMOKE_ANIM);

    insert(ROCKET_TAKEOFF_ANIM);
    insert(ROCKET_TRAIL_ANIM);

    insert(NUKE_BALL_ANIM);
    insert(PSI_WARNING_ANIM);
    insert(SQUID_GRAPPLE_ANIM);
    roots.into_iter().collect()
}

pub fn tolerant_anim_class_roots(rules: &RuleSet) -> Vec<String> {
    let mut roots = anim_class_roots(rules);
    roots.extend(
        rules
            .art()
            .building_anim_roots()
            .into_iter()
            .filter(|name| rules.anim_type_names.contains(name)),
    );

    roots.extend(
        rules
            .all_objects()
            .filter_map(crate::rules::art_data::shp_turret_anim_config)
            .flat_map(|row| {
                let damaged = row.damaged_variant.map(|variant| variant.anim_type);
                std::iter::once(row.anim_type).chain(damaged)
            })
            .filter(|name| rules.anim_type_names.contains(name)),
    );
    roots
}

pub fn log_unbound_combat_explosion_roots(unbound: usize) {
    if unbound == 0 {
        return;
    }
    log::info!("{unbound} AnimClass animation root(s) did not bind and will draw nothing");
}

pub(super) fn resolved_overlay_shp_ids(
    registry: &OverlayTypeRegistry,
    catalog: &EffectAssetCatalog,
    asset_manager: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
) -> BTreeSet<u8> {
    (0..registry.len().min(usize::from(u8::MAX) + 1))
        .map(|raw_id| raw_id as u8)
        .filter(|&overlay_id| {
            overlay_admitted(
                registry,
                catalog,
                asset_manager,
                overlay_id,
                theater_ext,
                theater_name,
            )
        })
        .collect()
}

fn overlay_admitted(
    registry: &OverlayTypeRegistry,
    catalog: &EffectAssetCatalog,
    asset_manager: &AssetManager,
    overlay_id: u8,
    theater_ext: &str,
    theater_name: &str,
) -> bool {
    let Some(name) = registry.name(overlay_id) else {
        return false;
    };
    match catalog.overlay_pictures.get(&overlay_id) {
        Some(picture) => picture.loaded,
        None => {
            load_overlay_shape(asset_manager, registry, name, theater_ext, theater_name).is_some()
        }
    }
}

pub fn load_overlay_shape(
    asset_manager: &AssetManager,
    registry: &OverlayTypeRegistry,
    name: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Option<(String, ShpFile)> {
    registry
        .shp_candidates(name, theater_ext, theater_name)
        .into_iter()
        .find_map(|candidate| {
            let loaded = asset_manager.load_file_from_mix(&candidate)?;
            let shp = ShpFile::from_bytes(&loaded.bytes).ok()?;
            Some((candidate, shp))
        })
}

fn authoritative_effect_roots(rules: &RuleSet) -> BTreeSet<String> {
    let mut roots = BTreeSet::new();
    let mut insert = |name: &str| {
        if let Some(name) = canonical_asset_id(name) {
            roots.insert(name);
        }
    };

    for particle in rules.particle_types_iter() {
        insert(&particle.image);
    }

    roots
}

fn canonical_asset_id(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_ascii_uppercase())
}

fn canonical_owned_asset_id(name: String) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() == name.len() && !trimmed.bytes().any(|byte| byte.is_ascii_lowercase()) {
        return Some(name);
    }
    Some(trimmed.to_ascii_uppercase())
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use std::hash::{Hash, Hasher};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn saved_overlay_suffix_runs_only_after_generic_shape_misses() {
        let Some((_, retail)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let bytes = retail.get_ref("SEAL.SHP").unwrap();
        let root = TestRoot::new();
        for name in ["GTFALL.SHP", "GAPRIM.SHP", "GTPRIM.SHP"] {
            std::fs::write(root.path().join(name), bytes).unwrap();
        }
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let mut processed =
            crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
                "[OverlayTypes]\n0=FALL\n1=PRIM\n[FALL]\nImage=GAFALL\n[PRIM]\nImage=GAPRIM\n",
            ))
            .process()
            .unwrap();
        let registry = OverlayTypeRegistry::from_processed_rules(&processed);
        assert!(load_overlay_shape(&assets, &registry, "FALL", "TEM", "TEMPERATE").is_none());

        processed.restore_object_image_loads("TEMPERATE").unwrap();
        let registry = OverlayTypeRegistry::from_processed_rules(&processed);
        assert_eq!(
            load_overlay_shape(&assets, &registry, "FALL", "TEM", "TEMPERATE")
                .unwrap()
                .0,
            "GTFALL.SHP"
        );
        assert_eq!(
            load_overlay_shape(&assets, &registry, "PRIM", "TEM", "TEMPERATE")
                .unwrap()
                .0,
            "GAPRIM.SHP",
            "a resident generic primary wins over the available suffix"
        );
    }

    #[test]
    fn available_count_preserves_existing_shadow_and_scheduler_semantics() {
        assert_eq!(available_effect_anim_frame_count(21, false, false), 21);
        assert_eq!(available_effect_anim_frame_count(20, false, true), 10);
        assert_eq!(available_effect_anim_frame_count(21, false, true), 10);
        assert_eq!(available_effect_anim_frame_count(20, true, true), 20);
        assert_eq!(available_effect_anim_frame_count(1, false, true), 1);
        assert_eq!(available_effect_anim_frame_count(0, false, true), 0);
    }

    #[test]
    fn catalog_keys_are_canonical_and_hash_independent_of_insertion_order() {
        let mut first = EffectAssetCatalog::default();
        first.set_for_test(" wake1 ", 21, 10);
        first.set_for_test("warPout", 16, 16);

        let mut second = EffectAssetCatalog::default();
        second.set_for_test("WARPOUT", 16, 16);
        second.set_for_test("WAKE1", 21, 10);

        assert_eq!(first, second);
        assert_eq!(first.raw_frame_count("Wake1"), Some(21));
        assert_eq!(first.effect_frame_count(" wake1 "), Some(10));
        assert_eq!(catalog_hash(&first), catalog_hash(&second));
        assert_eq!(
            first.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            vec!["WAKE1", "WARPOUT"]
        );
    }

    #[test]
    fn loose_binding_covers_unspawned_particle_and_omits_malformed_optional_assets() {
        let root = TestRoot::new();
        std::fs::write(root.path().join("FX.SHP"), shp_with_undecodable_pixels(6))
            .expect("write header-valid effect SHP");
        std::fs::write(root.path().join("BROKEN.SHP"), shp_with_truncated_table(4))
            .expect("write malformed effect SHP");
        let assets = AssetManager::from_loose_root_for_test(root.path());

        let ini = IniFile::from_str(
            "[Particles]\n\
             0=Cloud\n\
             1=Torn\n\
             2=Absent\n\
             [Cloud]\n\
             Image=FX\n\
             [Torn]\n\
             Image=BROKEN\n\
             [Absent]\n\
             Image=MISSING\n",
        );
        let mut rules = RuleSet::from_ini(&ini).expect("effect catalog rules");
        let art = ArtRegistry::from_ini(&IniFile::from_str("[FX]\nShadow=yes\n"));
        rules.install_art_data(art);

        let catalog = EffectAssetCatalog::bind(&rules, &assets, "TEM", "TEMPERATE");

        assert_eq!(catalog.raw_frame_count("FX"), Some(6));
        assert_eq!(catalog.effect_frame_count("FX"), Some(3));
        assert_eq!(catalog.raw_frame_count("BROKEN"), None);
    }

    #[test]
    fn declared_pictures_give_particle_counts_and_overlay_presence() {
        let root = TestRoot::new();
        std::fs::write(root.path().join("FX.SHP"), shp_with_undecodable_pixels(6))
            .expect("write effect SHP");
        let picture = crate::assets::picture_file::test_picture(4, 4, Some(4));
        std::fs::write(root.path().join("fx.png"), &picture).expect("write effect picture");
        std::fs::write(root.path().join("wall.png"), &picture).expect("write wall picture");
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let ini = IniFile::from_str(
            "[Particles]\n0=Cloud\n[Cloud]\nImage=FX\n\
             [OverlayTypes]\n0=PICWALL\n1=BAREWALL\n[PICWALL]\nWall=yes\n[BAREWALL]\nWall=yes\n",
        );
        let mut rules = RuleSet::from_ini(&ini).expect("effect catalog rules");
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[FX]\nShadow=yes\nPicture=fx.png\n[PICWALL]\nPicture=wall.png\n",
        )));

        let catalog = EffectAssetCatalog::bind(&rules, &assets, "TEM", "TEMPERATE");
        assert_eq!(catalog.raw_frame_count("FX"), Some(4), "the SHP holds 6");
        assert_eq!(catalog.effect_frame_count("FX"), Some(2));

        rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
        let available = rules.resolved_overlay_shp_ids(&assets, "TEM", "TEMPERATE");
        assert!(available.contains(&rules.overlay_registry().id_for_name("PICWALL").unwrap()));
        assert!(!available.contains(&rules.overlay_registry().id_for_name("BAREWALL").unwrap()));
        let loaded = rules.file_inputs_hash();
        assert!(
            rules
                .file_input_folder_files()
                .iter()
                .any(|name| name.eq_ignore_ascii_case("wall.png"))
        );

        std::fs::remove_file(root.path().join("wall.png")).unwrap();
        let assets = AssetManager::from_loose_root_for_test(root.path());
        rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
        assert_ne!(rules.file_inputs_hash(), loaded);
        assert!(rules.file_input_folder_files().is_empty());
    }

    #[test]
    fn an_overlay_picture_that_admits_what_its_shp_admits_keeps_the_retail_file_inputs() {
        use crate::assets::asset_manager::MediaArchiveMode;
        let dir = crate::assets::asset_manager::test_support::audio_test_install(
            "overlay-picture-file-inputs",
        );
        let ini = IniFile::from_str(
            "[OverlayTypes]
0=SHPWALL
1=NEWWALL
[SHPWALL]
Wall=yes
[NEWWALL]
Wall=yes
",
        );
        let mut rules = RuleSet::from_ini(&ini).expect("overlay rules");
        let shp_name = rules
            .overlay_registry()
            .shp_candidates("SHPWALL", "TEM", "TEMPERATE")
            .remove(0);

        let mut shp = vec![0_u8; 8 + 24];
        shp[2..4].copy_from_slice(&2u16.to_le_bytes());
        shp[4..6].copy_from_slice(&2u16.to_le_bytes());
        shp[6..8].copy_from_slice(&1u16.to_le_bytes());
        shp[12..14].copy_from_slice(&2u16.to_le_bytes());
        shp[14..16].copy_from_slice(&2u16.to_le_bytes());
        shp[28..32].copy_from_slice(&32u32.to_le_bytes());
        shp.extend_from_slice(&[1, 2, 3, 4]);
        std::fs::write(
            dir.path().join("ra2md.mix"),
            crate::map::source::test_support::make_new_format_mix_bytes(&[(
                shp_name.as_str(),
                shp.as_slice(),
            )]),
        )
        .unwrap();
        let picture = crate::assets::picture_file::test_picture(4, 4, Some(2));
        std::fs::write(dir.path().join("shpwall.png"), &picture).unwrap();
        std::fs::write(dir.path().join("newwall.png"), &picture).unwrap();
        let mut bound = |art: &str| {
            rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(art)));
            let assets = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
            (rules.file_inputs_hash(), rules.file_input_folder_files())
        };
        let (retail, retail_files) = bound("");
        assert!(retail_files.is_empty(), "{retail_files:?}");
        assert_eq!(
            bound("[SHPWALL]\nPicture=shpwall.png\n"),
            (retail, Vec::new())
        );
        let (added, files) = bound("[NEWWALL]\nPicture=newwall.png\n");
        assert_ne!(added, retail);
        assert_eq!(files, ["newwall.png"]);

        std::fs::write(
            dir.path().join("ra2md.mix"),
            crate::map::source::test_support::make_new_format_mix_bytes(&[(
                "unrelated.bin",
                b"fixture".as_slice(),
            )]),
        )
        .unwrap();
        assert_eq!(bound("[SHPWALL]\nPicture=shpwall.png\n").0, retail);
        std::fs::write(dir.path().join("shpwall.png"), b"not a picture").unwrap();
        assert_ne!(bound("[SHPWALL]\nPicture=shpwall.png\n").0, retail);
    }

    #[test]
    fn vehicle_parachute_canopy_binds_through_the_production_load() {
        let root = TestRoot::new();
        std::fs::write(
            root.path().join("VEHCHUTE.SHP"),
            shp_with_undecodable_pixels(6),
        )
        .expect("write canopy SHP");
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let art = IniFile::from_str("[PARACH]\nLoopCount=-1\n[VEHCHUTE]\nLoopCount=-1\n");

        let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
            "[Animations]\n0=VEHCHUTE\n1=PARACH\n\
             [General]\nParachute=PARACH\nVehicleParachute=vehchute\n",
        ))
        .process_with_fixed_art(&art)
        .expect("production retained Rules read");
        let mut rules =
            RuleSet::from_processed_rules(&processed).expect("project the processed rules");
        rules.install_art_data(ArtRegistry::from_ini(&art));

        assert!(
            rules.npatch(),
            "the fixture's VehicleParachute key turns NPatch on"
        );
        assert_eq!(
            rules.general.vehicle_parachute.as_deref(),
            Some("VEHCHUTE"),
            "the extension reader publishes the pointer"
        );
        let roots = anim_class_roots(&rules);
        assert!(
            roots.iter().any(|root| root == "VEHCHUTE"),
            "the canopy's art root follows the extension pointer"
        );
        rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
        assert_eq!(
            rules
                .art()
                .anim_runtime_config("VEHCHUTE")
                .and_then(|config| config.raw_shp_frame_count),
            Some(6),
            "the bound canopy carries the SHP's physical frame bounds"
        );
        assert!(rules.art().scheduler_anim_types().contains("VEHCHUTE"));
    }

    #[test]
    fn ares_canopy_key_alone_activates_its_reader_and_asset_root() {
        let _stock = crate::rules::ares_switch::read_ares_way(false);
        let art = IniFile::from_str("[TYPECHUTE]\nLoopCount=-1\n");
        let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
            "[Animations]\n0=TYPECHUTE\n[InfantryTypes]\n0=E1\n\
             [E1]\nParachute.Anim=TYPECHUTE\n",
        ))
        .process_with_fixed_art(&art)
        .unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert!(rules.ares());
        assert_eq!(
            rules
                .object("E1")
                .unwrap()
                .techno_combat()
                .presentation()
                .parachute_anim(),
            Some("TYPECHUTE")
        );
        assert!(
            anim_class_roots(&rules)
                .iter()
                .any(|name| name == "TYPECHUTE")
        );
        rules.install_art_fixture(ArtRegistry::from_ini(&art));
        rules.bind_anim_frame_count_for_test("TYPECHUTE", 6);
        let mut sim = crate::sim::world::Simulation::new();
        sim.entities_mut_for_test().insert(
            crate::sim::game_entity::GameEntity::test_default_of_category(
                1,
                "E1",
                "Americans",
                10,
                11,
                crate::map::entities::EntityCategory::Infantry,
            ),
        );
        *sim.interner = crate::sim::intern::test_interner();
        let anim = sim.attach_parachute_anim(&rules, 1).unwrap();
        assert_eq!(
            sim.interner.resolve(sim.anim(anim).unwrap().type_id()),
            "TYPECHUTE"
        );
    }

    #[test]
    fn ares_canopy_type_and_country_bind_through_the_production_load() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::sim::game_entity::GameEntity;
        use crate::sim::world::Simulation;

        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let root = TestRoot::new();
        std::fs::write(
            root.path().join("TYPECHUTE.SHP"),
            shp_with_undecodable_pixels(6),
        )
        .unwrap();
        std::fs::write(
            root.path().join("COUNTRYCHUTE.SHP"),
            shp_with_undecodable_pixels(8),
        )
        .unwrap();
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let art = IniFile::from_str("[TYPECHUTE]\nLoopCount=-1\n[COUNTRYCHUTE]\nLoopCount=-1\n");
        let mut stack = RulesLayerStack::new(IniFile::from_str(
            "[Animations]\n0=TYPECHUTE\n1=PARACH\n2=COUNTRYCHUTE\n\
             [InfantryTypes]\n0=E1\n[E1]\nParachute.Anim=TYPECHUTE\n\
             [Countries]\n0=Americans\n[Americans]\nSide=GDI\nParachute.Anim=COUNTRYCHUTE\n",
        ));
        let processed = stack.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        let roots = anim_class_roots(&rules);
        assert!(roots.iter().any(|name| name == "TYPECHUTE"));
        assert!(roots.iter().any(|name| name == "COUNTRYCHUTE"));
        rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
        assert_eq!(
            rules
                .art()
                .anim_runtime_config("TYPECHUTE")
                .unwrap()
                .raw_shp_frame_count,
            Some(6)
        );
        assert_eq!(
            rules
                .art()
                .anim_runtime_config("COUNTRYCHUTE")
                .unwrap()
                .raw_shp_frame_count,
            Some(8)
        );

        let mut sim = Simulation::new();
        sim.entities_mut_for_test()
            .insert(GameEntity::test_default_of_category(
                1,
                "E1",
                "Americans",
                10,
                11,
                crate::map::entities::EntityCategory::Infantry,
            ));
        *sim.interner = crate::sim::intern::test_interner();
        let owner = sim.entities().get(1).unwrap().owner();
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner,
                0,
                Some(owner),
                true,
                0,
                10,
            ));
        let attach = |sim: &mut Simulation, rules: &RuleSet| {
            let anim = sim.attach_parachute_anim(rules, 1).unwrap();
            Simulation::wind_down_parachute_anim(sim.substrate_mut_for_test(), 1);
            assert_eq!(sim.anim(anim).unwrap().owner_entity(), Some(1));
            assert_eq!(sim.anim(anim).unwrap().runtime().loop_remaining, 0);
            sim.interner
                .resolve(sim.anim(anim).unwrap().type_id())
                .to_owned()
        };
        assert_eq!(attach(&mut sim, &rules), "TYPECHUTE");
        stack.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[E1]\nParachute.Anim=UNKNOWN\n"),
        );
        let processed = stack.process_with_fixed_art(&art).unwrap();
        let mut retained = RuleSet::from_processed_rules(&processed).unwrap();
        retained.install_art_fixture(rules.art().clone());
        assert_eq!(attach(&mut sim, &retained), "TYPECHUTE");
        stack.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[E1]\nParachute.Anim=<none>\n"),
        );
        let processed = stack.process_with_fixed_art(&art).unwrap();
        let mut cleared = RuleSet::from_processed_rules(&processed).unwrap();
        cleared.install_art_fixture(rules.art().clone());
        assert_eq!(attach(&mut sim, &cleared), "COUNTRYCHUTE");
    }

    #[test]
    fn tolerant_binder_keeps_imageless_roots_and_follows_next_chains() {
        let root = TestRoot::new();
        std::fs::write(
            root.path().join("ALPHA.SHP"),
            shp_with_undecodable_pixels(6),
        )
        .expect("write root SHP");
        std::fs::write(root.path().join("BETA.SHP"), shp_with_undecodable_pixels(4))
            .expect("write chained SHP");
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let art = IniFile::from_str("[ALPHA]\nNext=BETA\n[BETA]\nRate=450\n[ABSENT]\nRate=450\n");

        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[Animations]\n0=ALPHA\n1=BETA\n2=ABSENT\n"),
            &art,
        )
        .expect("anim rules");
        rules.install_art_data(ArtRegistry::from_ini(&art));

        let skipped = rules.bind_anim_class_assets(
            &["ABSENT".to_string(), "ALPHA".to_string()],
            &assets,
            "TEM",
            "TEMPERATE",
        );

        assert_eq!(skipped, 0, "AnimRead427D00 succeeds with a null image");
        let bound = rules.art().scheduler_anim_types();
        assert!(bound.contains("ALPHA"));
        assert!(bound.contains("BETA"), "Next= chain is bound with its root");
        assert!(bound.contains("ABSENT"));
        let absent = rules.art().anim_runtime_config("ABSENT").unwrap();
        assert_eq!(
            (absent.raw_shp_frame_count, absent.end, absent.loop_end),
            (Some(0), 0, 0)
        );
        assert_eq!(rules.art().anim_runtime_config("BETA").unwrap().end, 4);
    }

    #[test]
    fn self_attached_damage_animation_binds_and_reaches_the_helpers_death_weapon() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let root = TestRoot::new();
            std::fs::write(
                root.path().join("PULSE.SHP"),
                shp_with_undecodable_pixels(6),
            )
            .unwrap();
            let assets = AssetManager::from_loose_root_for_test(root.path());

            let ini = crate::sim::arena_fixture::clear_ground_ini(
                "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=HELPER\n1=VICTIM\n\
             [HELPER]\nStrength=1\nArmor=target\nExplodes=yes\nDeathWeapon=BURST\n\
             AttachEffect.Duration=-1\nAttachEffect.Animation=PULSE\n\
             [VICTIM]\nStrength=1000\nArmor=heavy\n[ArmorTypes]\ntarget=0%\n\
             [Animations]\n0=DUMMY\n1=ELECTRO\n2=PULSE\n\
             [CombatDamage]\nFlameDamage2=FIRE\n[Warheads]\n0=FIRE\n1=BLAST\n\
             [FIRE]\nCellSpread=.3\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nVersus.target=100%\n\
             [BLAST]\nCellSpread=1\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [WeaponTypes]\n0=BURST\n[BURST]\nDamage=100\nRange=1\nProjectile=INVISO\nWarhead=BLAST\n\
             [Projectiles]\n0=INVISO\n[INVISO]\nInviso=yes\n",
            );
            let art = IniFile::from_str("[PULSE]\nRate=900\nLoopCount=-1\nDamage=10\n");
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
            rules.install_art_data(ArtRegistry::from_ini(&art));
            let roots = anim_class_roots(&rules);
            rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
            assert_eq!(
                rules
                    .art()
                    .anim_runtime_config("PULSE")
                    .unwrap()
                    .raw_shp_frame_count,
                ares_way.then_some(6),
            );
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let helper = sim
                .spawn_object("HELPER", "Americans", 20, 20, 0, &rules)
                .unwrap();
            let victim = sim
                .spawn_object("VICTIM", "Russians", 21, 20, 0, &rules)
                .unwrap();
            for _ in 0..8 {
                sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 22);
            }
            let alive = sim
                .entities()
                .get(helper)
                .is_some_and(|entity| entity.is_object_alive());
            assert_eq!(alive, !ares_way);
            assert_eq!(
                sim.entities().get(victim).unwrap().health.current() < 1000,
                ares_way,
                "the self animation must reach the real death-weapon receiver",
            );
        }
    }

    fn catalog_hash(catalog: &EffectAssetCatalog) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        catalog.hash(&mut hasher);
        hasher.finish()
    }

    fn shp_with_undecodable_pixels(frame_count: u16) -> Vec<u8> {
        let mut data = vec![0_u8; 8 + usize::from(frame_count) * 24];
        data[6..8].copy_from_slice(&frame_count.to_le_bytes());

        data[12..14].copy_from_slice(&1_u16.to_le_bytes());
        data[14..16].copy_from_slice(&1_u16.to_le_bytes());
        data
    }

    fn shp_with_truncated_table(frame_count: u16) -> Vec<u8> {
        let mut data = vec![0_u8; 8];
        data[6..8].copy_from_slice(&frame_count.to_le_bytes());
        data
    }

    static NEXT_TEST_ROOT: AtomicU64 = AtomicU64::new(0);

    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new() -> Self {
            let serial = NEXT_TEST_ROOT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "jimao-effect-catalog-{}-{serial}",
                std::process::id()
            ));
            std::fs::create_dir(&path).expect("create unique effect catalog test root");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod anim_class_root_tests {
    use super::anim_class_roots;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn bridge_roots_preserve_literal_factory_tokens_and_unread_types() {
        let rules = RuleSet::from_ini(&IniFile::from_str(

            "[Animations]\n0=FX\n[General]\nMetallicDebris=ONE, FX, none, ,D,ONE\n\
             BridgeExplosions=FX, FX,none,<none>\n",
        ))
        .unwrap();
        let roots = anim_class_roots(&rules);
        for name in ["ONE", " FX", " NONE", " ", "D", "FX"] {
            assert!(roots.iter().any(|root| root == name), "{name:?}: {roots:?}");
        }
        assert!(!roots.iter().any(|root| root == "NONE"));
    }

    #[test]
    fn roots_cover_teleport_superweapon_and_lightning_producers() {
        let rules = RuleSet::from_ini(&IniFile::from_str(

            "[Animations]\n0=MYCLOUD1\n1=MYCLOUD2\n2=MYBOLT\n\
             [General]\nBehind=MYBEHIND\nWarpOut=MYWARP\nIronCurtainInvokeAnim=MYIRON\n\
             ForceShieldInvokeAnim=MYSHIELD\nIonBlast=MYRING\n\
             DominatorFirstAnim=MYHEAD\nDominatorSecondAnim=MYLOC\n\
             WeatherConClouds=MYCLOUD1,MYCLOUD2\nWeatherConBolts=MYBOLT\n\
             [CombatDamage]\nControlledAnimationType=MYMIND\n\
             PermaControlledAnimationType=MYPERMA\n",
        ))
        .expect("rules");
        let roots = anim_class_roots(&rules);
        for name in [
            "MYBEHIND", "MYWARP", "MYIRON", "MYSHIELD", "MYRING", "MYCLOUD1", "MYCLOUD2", "MYBOLT",
            "MYHEAD", "MYLOC", "MYMIND", "MYPERMA",
        ] {
            assert!(
                roots.iter().any(|root| root == name),
                "{name} missing: {roots:?}"
            );
        }
    }

    #[test]
    fn roots_cover_ore_twinkle_and_producer_literals() {
        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nOreTwinkle=MYTWINKLE\n"))
            .expect("rules");
        let roots = anim_class_roots(&rules);
        for name in [
            "MYTWINKLE",
            "XGRYMED1",
            "XGRYMED2",
            "XGRYSML1",
            "V3TAKOFF",
            "V3TRAIL",
        ] {
            assert!(
                roots.iter().any(|root| root == name),
                "{name} missing: {roots:?}"
            );
        }
    }

    #[test]
    fn roots_cover_overlay_and_voxel_death_producers() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nBarrelExplode=MYBLAST\n[VoxelAnims]\n0=MYCHUNK\n\
             [MYCHUNK]\nExpireAnim=MYEXPIRE\nBounceAnim=MYBOUNCE\n\
             [Animations]\n999=FIRE3\n",
        ))
        .unwrap();
        let roots = anim_class_roots(&rules);
        for name in ["MYBLAST", "MYEXPIRE", "MYBOUNCE", "FIRE3"] {
            assert!(
                roots.iter().any(|root| root == name),
                "{name} absent: {roots:?}"
            );
        }
    }

    #[test]
    fn roots_cover_powerup_pickup_anims() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Animations]\n0=MONEY\n1=SPEED\n\
             [Powerups]\nMoney=20,MONEY,yes,2000\nUnit=20,<none>,no\nSpeed=10,SPEED,yes,1.2\n\
             Armor=10,UNREGISTERED,yes,1.5\n",
        ))
        .expect("rules");
        let roots = anim_class_roots(&rules);
        assert!(roots.iter().any(|root| root == "MONEY"), "{roots:?}");
        assert!(roots.iter().any(|root| root == "SPEED"), "{roots:?}");
        assert!(
            roots
                .iter()
                .all(|root| root != "NONE" && root != "<NONE>" && root != "UNREGISTERED")
        );
    }
}
