use crate::assets::asset_manager::AssetManager;
use crate::assets::hva_file::HvaFile;
use crate::rules::art_data;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum VxlLayer {

    Composite,

    Body,

    Turret,

    Barrel,

    Shadow,
}

pub const NO_SPAWN_ALT_SUFFIX: &str = "WO";

pub fn unit_atlas_variants(type_id: &str, rules: Option<&RuleSet>) -> Vec<String> {
    let object = rules.and_then(|rules| rules.object(type_id));
    let mut variants = vec![type_id.to_string()];

    if let Some(unloading_type) = object
        .and_then(|object| object.unloading_class.as_deref())
        .filter(|unloading_type| rules.is_some_and(|rules| rules.object(unloading_type).is_some()))
    {
        variants.push(unloading_type.to_string());
    }

    if object.is_some_and(ObjectType::no_spawn_alt) {

        variants.push(format!("{type_id}{NO_SPAWN_ALT_SUFFIX}"));
    }

    if rules.is_some_and(RuleSet::ares) {

        let unloading = object
            .filter(|object| object.harvester)
            .and_then(|object| object.unloading_class.as_deref())
            .and_then(|id| rules?.object(id));
        for model in [object, unloading].into_iter().flatten() {
            if let Some(image) = model.water_image()
                && !variants.iter().any(|variant| variant == image)
            {
                variants.push(image.to_owned());
            }
        }
    }

    variants
}

pub fn voxel_image_id(type_id: &str, rules: Option<&RuleSet>) -> String {
    let Some(rules) = rules else {
        return type_id.trim().to_uppercase();
    };
    let object = rules.object(type_id);
    let image = match object.and_then(ObjectType::voxel_image_load) {
        Some(retained) => retained.to_owned(),
        None => {
            let rules_image = object.map_or(type_id, |object| object.image.as_str());
            if rules.general.art_image_swap {
                rules.art().resolve_effective_image_id(type_id, rules_image)
            } else {
                rules_image.to_owned()
            }
        }
    };
    image.trim().to_uppercase()
}

pub fn indexed_turret_count(type_id: &str, rules: Option<&RuleSet>) -> i32 {
    object_indexed_turret_count(rules.and_then(|rules| rules.object(type_id)))
}

pub fn object_indexed_turret_count(object: Option<&ObjectType>) -> i32 {
    object
        .filter(|object| object.category == ObjectCategory::Vehicle && !object.is_gattling)
        .map_or(0, |object| object.turret_count.max(0))
}

pub fn voxel_turret_index(type_id: &str, rules: Option<&RuleSet>, current: i32) -> i32 {
    object_voxel_turret_index(rules.and_then(|rules| rules.object(type_id)), current)
}

pub fn object_voxel_turret_index(object: Option<&ObjectType>, current: i32) -> i32 {
    if object_indexed_turret_count(object) > 0 {
        current
    } else {
        0
    }
}

pub fn draws_turret_parts(type_id: &str, rules: Option<&RuleSet>, current: i32) -> bool {
    object_draws_turret_parts(rules.and_then(|rules| rules.object(type_id)), current)
}

pub fn object_draws_turret_parts(object: Option<&ObjectType>, current: i32) -> bool {
    object.is_some_and(|object| {
        object.category == ObjectCategory::Vehicle
            && (object.has_turret || (object.turret_count > 0 && current != -1))
    })
}

pub fn voxel_gun_basename(image: &str, layer: VxlLayer, index: i32) -> String {
    let part = match layer {
        VxlLayer::Turret => "TUR",
        VxlLayer::Barrel => "BARL",
        _ => unreachable!("only gun layers have a gun basename"),
    };
    if index == 0 {
        format!("{image}{part}")
    } else {
        format!("{image}{part}{index}")
    }
}

pub fn building_voxel_names(
    type_id: &str,
    rules: Option<&RuleSet>,
) -> Option<(Option<String>, String)> {
    let object = rules?.object(type_id)?;
    if object.category != ObjectCategory::Building
        || !(object.turret_anim_is_voxel || object.barrel_anim_is_voxel)
    {
        return None;
    }
    let image = object.turret_anim.as_deref().unwrap_or("");
    Some(building_voxel_pair_names(image, None))
}

pub(crate) fn building_voxel_read_names(
    body: &crate::rules::ini_parser::IniSection,
) -> Option<(Option<String>, String)> {
    let turret = body.read_bool("TurretAnimIsVoxel", false);
    let barrel = body.read_bool("BarrelAnimIsVoxel", false);
    if !(turret || barrel) {
        return None;
    }
    let name = body.read_string("TurretAnim", "", 16);
    let explicit = barrel.then(|| body.read_string("VoxelBarrelFile", "", 16));
    Some(building_voxel_pair_names(&name, explicit.as_deref()))
}

pub(crate) fn building_voxel_pair_names(
    image: &str,
    explicit_barrel: Option<&str>,
) -> (Option<String>, String) {
    let image = image.to_ascii_uppercase();
    let split = image.get(4..).and_then(|suffix| suffix.find("TUR"));
    match split {
        Some(offset) => {
            let barrel = format!("{}BARL", &image[..offset + 4]);
            (Some(image), barrel)
        }
        None => (None, explicit_barrel.unwrap_or(&image).to_ascii_uppercase()),
    }
}

pub fn seed_layers_for(
    asset_manager: &AssetManager,
    type_id: &str,
    rules: Option<&RuleSet>,
) -> Vec<(VxlLayer, i32)> {
    let Some(model) = super::voxel_asset_catalog::load_voxel_model(asset_manager, type_id, rules)
    else {
        return Vec::new();
    };
    let building = rules
        .and_then(|rules| rules.object(type_id))
        .is_some_and(|object| object.category == ObjectCategory::Building);
    if building {
        let mut layers = Vec::new();
        if model.auxiliary().is_some() {
            layers.push((VxlLayer::Turret, 0));
        }
        if model.barrel().is_some() {
            layers.push((VxlLayer::Barrel, 0));
        }
        return layers;
    }
    if !draws_turret_parts(type_id, rules, 0) {
        return model
            .main()
            .map_or_else(Vec::new, |_| vec![(VxlLayer::Composite, 0)]);
    }
    let mut layers = Vec::new();
    if model.main().is_some() {
        layers.push((VxlLayer::Body, 0));
    }
    let count = indexed_turret_count(type_id, rules);
    if count > 0 {
        for i in 0..model.indexed_count() {
            let (t, b) = model.indexed_parts(i);
            if t.is_some() {
                layers.push((VxlLayer::Turret, i as i32));
            }
            if b.is_some() {
                layers.push((VxlLayer::Barrel, i as i32));
            }
        }
    } else {
        if model.auxiliary().is_some() {
            layers.push((VxlLayer::Turret, 0));
        }
        if model.barrel().is_some() {
            layers.push((VxlLayer::Barrel, 0));
        }
    }
    layers
}

pub fn detect_hva_frame_count(
    asset_manager: &AssetManager,
    type_id: &str,
    layer: VxlLayer,
    turret_index: i32,
    rules: Option<&RuleSet>,
) -> u32 {
    if layer == VxlLayer::Shadow {
        return 1;
    }
    if rules.and_then(|rules| rules.object(type_id)).is_some() {
        let Some(model) =
            super::voxel_asset_catalog::load_voxel_model(asset_manager, type_id, rules)
        else {
            return 1;
        };
        let indexed = indexed_turret_count(type_id, rules) > 0;
        let part = match layer {
            VxlLayer::Body | VxlLayer::Composite => model.main(),
            VxlLayer::Turret if indexed => usize::try_from(turret_index)
                .ok()
                .and_then(|i| model.indexed_parts(i).0),
            VxlLayer::Barrel if indexed => usize::try_from(turret_index)
                .ok()
                .and_then(|i| model.indexed_parts(i).1),
            VxlLayer::Turret => model.auxiliary(),
            VxlLayer::Barrel => model.barrel(),
            VxlLayer::Shadow => None,
        };
        return part
            .and_then(|part| part.hva())
            .map_or(1, |hva| hva.frame_count.max(1));
    }
    let hva_name: String = if let Some((turret, barrel)) = building_voxel_names(type_id, rules) {
        let image = match layer {
            VxlLayer::Turret => turret,
            VxlLayer::Barrel => Some(barrel),
            _ => None,
        };
        let Some(image) = image else {
            return 1;
        };
        format!("{image}.HVA")
    } else {
        let image = voxel_image_id(type_id, rules);
        match layer {
            VxlLayer::Composite | VxlLayer::Body => art_data::voxel_asset_names(&image).1,
            VxlLayer::Turret | VxlLayer::Barrel => {
                format!("{}.HVA", voxel_gun_basename(&image, layer, turret_index))
            }

            VxlLayer::Shadow => return 1,
        }
    };

    let frame_count: u32 = asset_manager
        .get_ref(&hva_name)
        .and_then(|data| HvaFile::from_bytes(data).ok())
        .map(|h| h.frame_count)
        .unwrap_or(1);
    frame_count.max(1)
}
