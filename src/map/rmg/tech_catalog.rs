use crate::map::rmg::phases::tech_buildings::TechType;
use crate::map::rmg::phases::urban_areas::SpawnFoots;
use crate::rules::foundation::{FOUNDATION_TABLE, read_foundation};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

pub fn resolve(names: &[String], art: &IniFile) -> Vec<TechType> {
    names
        .iter()
        .map(|name| TechType {
            name: name.clone(),
            footprint: footprint_for(art, name),
        })
        .collect()
}

pub fn resolve_jim_urban(
    rules: &crate::rules::ruleset::RuleSet,
    art: &IniFile,
    tech: &[TechType],
    extras: &crate::map::rmg::extras::ExtrasSettings,
    theater_ext: &str,
    theater_name: &str,
    seed: u16,
    has_file: impl Fn(&str) -> bool,
) -> crate::map::rmg::phases::urban_areas::UrbanCatalog {
    use crate::map::rmg::phases::urban_areas::{UrbanCatalog, UrbanFoot, UrbanStructure};
    const SET_APART: [&str; 18] = [
        "wall",
        "fence",
        "gate",
        "corner",
        "middle",
        "gum",
        "barricade",
        "hedge",
        "light",
        "lamp",
        "pole",
        "sign",
        "barrel",
        "dumpster",
        "mail",
        "booth",
        "flag",
        "bench",
    ];
    const INFANTRY: [&str; 6] = ["CIV1", "CIV2", "CIV3", "CIVA", "CIVB", "CIVC"];
    const VEHICLES: [&str; 8] = [
        "TRUCKA", "TRUCKB", "COP", "EUROC", "SUVW", "SUVB", "FTRK", "AMBU",
    ];

    let surveyed = surveyed_urban_names(theater_name);
    let surveyed_props = surveyed_urban_names(&format!("{theater_name}.PROPS")).unwrap_or_default();
    let mut props = Vec::new();
    let registry = rules.art();
    let mut families: Vec<(String, Vec<UrbanStructure>)> = Vec::new();
    for id in &rules.building_ids {
        let Some(object) = rules.object(id) else {
            continue;
        };
        let upper = id.to_ascii_uppercase();
        if surveyed_props.contains(&upper.as_str()) {

            let footprint = footprint_for(art, id);
            let bytes = upper.as_bytes();
            let piece = bytes.len() >= 2
                && bytes[bytes.len() - 1].is_ascii_alphabetic()
                && bytes[bytes.len() - 2].is_ascii_digit();
            if footprint.len() == 1
                && !piece
                && body_art_exists(
                    registry,
                    id,
                    &object.image,
                    theater_ext,
                    theater_name,
                    &has_file,
                )
            {
                props.push(UrbanStructure {
                    name: id.clone(),
                    footprint: Some(footprint),
                });
                continue;
            }
        }
        if surveyed
            .as_ref()
            .is_some_and(|names| !names.contains(&upper.as_str()))
        {
            continue;
        }
        if !(upper.starts_with("CA") || upper.starts_with("CT") || upper.starts_with("CI"))
            || object.capturable
            || tech.iter().any(|tech| tech.name.eq_ignore_ascii_case(id))
        {
            continue;
        }
        let name = object
            .name
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if SET_APART.iter().any(|word| name.contains(word)) {
            continue;
        }
        let footprint = footprint_for(art, id);
        let (w, h) = footprint
            .iter()
            .fold((0, 0), |(w, h), &(dx, dy)| (w.max(dx + 1), h.max(dy + 1)));
        if w < 2 || h < 2 || footprint.len() > 30 {
            continue;
        }
        if !body_art_exists(
            registry,
            id,
            &object.image,
            theater_ext,
            theater_name,
            &has_file,
        ) {
            continue;
        }

        let bytes = upper.as_bytes();
        let end = bytes.len();
        if end >= 2 && bytes[end - 1].is_ascii_alphabetic() && bytes[end - 2].is_ascii_digit() {
            continue;
        }

        let family = upper
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_string();
        let entry = UrbanStructure {
            name: id.clone(),
            footprint: Some(footprint),
        };
        match families.iter_mut().find(|(name, _)| *name == family) {
            Some((_, members)) => members.push(entry),
            None => families.push((family, vec![entry])),
        }
    }

    const MAIN_FAMILY_TYPES: usize = 3;
    const LIST_TYPES: usize = 12;
    let mut rng = crate::map::rmg::RmgRng::new(seed ^ 0x5EED);
    let mut structures = Vec::new();
    let mut draw = |families: &mut Vec<(String, Vec<UrbanStructure>)>, min: usize| {
        let eligible: Vec<usize> = (0..families.len())
            .filter(|&index| families[index].1.len() >= min)
            .collect();
        let total: i32 = eligible
            .iter()
            .map(|&index| families[index].1.len() as i32)
            .sum();
        if total == 0 {
            return None;
        }
        let mut pick = rng.uniform(0, total - 1);
        for &index in &eligible {
            let size = families[index].1.len() as i32;
            if pick < size {
                return Some(families.remove(index).1);
            }
            pick -= size;
        }
        None
    };
    if let Some(main) = draw(&mut families, MAIN_FAMILY_TYPES).or_else(|| draw(&mut families, 1)) {
        structures.extend(main);
    }
    while structures.len() < LIST_TYPES {
        match draw(&mut families, 1) {
            Some(more) => structures.extend(more),
            None => break,
        }
    }
    let feet = |names: &[&str]| {
        names
            .iter()
            .filter(|name| rules.object(name).is_some())
            .map(|name| UrbanFoot {
                name: (*name).to_string(),
                known: true,
            })
            .collect()
    };

    let named = |names: &[String]| -> Vec<UrbanStructure> {
        names
            .iter()
            .filter_map(|name| {
                let id = rules
                    .building_ids
                    .iter()
                    .find(|id| id.eq_ignore_ascii_case(name))?;
                let object = rules.object(id)?;
                body_art_exists(
                    registry,
                    id,
                    &object.image,
                    theater_ext,
                    theater_name,
                    &has_file,
                )
                .then(|| UrbanStructure {
                    name: id.clone(),
                    footprint: Some(footprint_for(art, id)),
                })
            })
            .collect()
    };
    UrbanCatalog {
        structures,
        infantry: feet(&INFANTRY),
        vehicles: feet(&VEHICLES),
        props,
        trees: street_trees(theater_name),
        farms: named(&extras.farms),
        landmarks: named(&extras.landmarks),
        derelicts: named(&if extras.derelicts.is_empty() {
            crate::map::rmg::extras::derelict_types_from_lists(
                rules.build_const_types(),
                &rules.build_barracks_types,
                &rules.build_tech_types,
                &rules.build_weapons_types,
            )
        } else {
            extras.derelicts.clone()
        }),
        civilians: spawn_civilians(rules),
        animals: spawn_animals(rules),
        wild: spawn_wild(rules),
    }
}

fn water_only(object: &crate::rules::object_type::ObjectType) -> bool {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    matches!(object.speed_type, SpeedType::Float | SpeedType::FloatBeach)
        || object.movement_zone == MovementZone::Water
}

fn split_by_water<'a>(
    rules: &RuleSet,
    ids: impl Iterator<Item = &'a String>,
    keep: impl Fn(&crate::rules::object_type::ObjectType) -> bool,
) -> (Vec<String>, Vec<String>) {
    let (lower, upper) = ids.size_hint();
    let cap = upper.unwrap_or(lower);
    let mut land = Vec::with_capacity(cap);
    let mut water = Vec::with_capacity(cap);
    for id in ids {
        let Some(object) = rules.object(id) else {
            continue;
        };
        if !keep(object) {
            continue;
        }
        if water_only(object) {
            water.push(id.clone());
        } else {
            land.push(id.clone());
        }
    }
    (land, water)
}

fn spawn_civilians(rules: &RuleSet) -> SpawnFoots {

    let is_civilian = |object: &crate::rules::object_type::ObjectType| {
        object.civilian
            && !object
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with("Animal "))
    };
    let is_traffic = |object: &crate::rules::object_type::ObjectType| {
        object.tech_level < 0
            && !object.allowed_to_start_in_multiplayer

            && object.techno_category
                == crate::rules::ini_value::TechnoTypeCategory::TransportVehicle

            && !object
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with("Animal "))
    };
    let (infantry, water_infantry) = split_by_water(rules, rules.infantry_ids.iter(), is_civilian);
    let (vehicles, water_vehicles) = split_by_water(rules, rules.vehicle_ids.iter(), is_traffic);
    SpawnFoots {
        infantry,
        vehicles,
        water_infantry,
        water_vehicles,
    }
}

fn spawn_animals(rules: &RuleSet) -> SpawnFoots {
    let animal = |object: &crate::rules::object_type::ObjectType| {
        object
            .name
            .as_deref()
            .is_some_and(|name| name.starts_with("Animal "))
    };
    let (infantry, water_infantry) = split_by_water(rules, rules.infantry_ids.iter(), animal);
    let (vehicles, water_vehicles) = split_by_water(rules, rules.vehicle_ids.iter(), animal);
    SpawnFoots {
        infantry,
        vehicles,
        water_infantry,
        water_vehicles,
    }
}

fn spawn_wild(rules: &RuleSet) -> SpawnFoots {
    let buildable = |object: &crate::rules::object_type::ObjectType| {
        object.tech_level >= 0
            && !object.owner.is_empty()
            && !object.civilian
            && !object.harvester
            && !object.engineer
            && !object.infiltrate
            && object.deploys_into.is_none()

            && !matches!(
                object.techno_category,
                crate::rules::ini_value::TechnoTypeCategory::AirCombatSupport
                    | crate::rules::ini_value::TechnoTypeCategory::AirTransport
            )
            && !object.prerequisite.is_empty()
            && object.weapon_list.iter().any(|weapon| weapon.is_some())
            && !object
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with("Animal "))
    };
    let (infantry, water_infantry) = split_by_water(rules, rules.infantry_ids.iter(), buildable);
    let (vehicles, water_vehicles) = split_by_water(rules, rules.vehicle_ids.iter(), buildable);
    SpawnFoots {
        infantry,
        vehicles,
        water_infantry,
        water_vehicles,
    }
}

fn body_art_exists(
    registry: &crate::rules::art_data::ArtRegistry,
    id: &str,
    rules_image: &str,
    theater_ext: &str,
    theater_name: &str,
    has_file: &impl Fn(&str) -> bool,
) -> bool {
    if let Some((section, decl)) = registry.resolve_declared_picture(id, rules_image) {
        return registry
            .find_picture(section, decl, theater_name, |file| {
                has_file(file).then_some(())
            })
            .is_some();
    }
    let image_id = registry.resolve_effective_image_id(id, rules_image);
    crate::rules::art_data::building_body_shp_candidates(
        Some(registry),
        rules_image,
        &image_id,
        theater_ext,
        theater_name,
    )
    .iter()
    .any(|file| has_file(file))
}

fn street_trees(theater_name: &str) -> Vec<String> {
    use crate::rules::object_image::ImageTheater;
    let range = match ImageTheater::from_name(theater_name) {
        ImageTheater::Snow => 20..=28,
        ImageTheater::Desert => 31..=36,
        _ => 1..=12,
    };
    range.map(|index| format!("TREE{index:02}")).collect()
}

fn surveyed_urban_names(theater_name: &str) -> Option<Vec<&'static str>> {
    const SURVEY: &str = include_str!("urban_survey.ini");
    let header = format!("[{}]", theater_name.to_ascii_uppercase());
    let mut lines = SURVEY.lines();
    lines.by_ref().find(|line| line.trim() == header)?;
    Some(
        lines
            .take_while(|line| !line.trim().is_empty() && !line.starts_with('['))
            .flat_map(str::split_whitespace)
            .collect(),
    )
}

pub fn resolve_ares_urban(
    settings: &crate::map::rmg::RmgSettings,
    processed: &crate::rules::native_processing::ProcessedRulesLayers,
    art: &IniFile,
) -> crate::map::rmg::phases::urban_areas::UrbanCatalog {
    use crate::map::rmg::phases::urban_areas::{UrbanCatalog, UrbanFoot, UrbanStructure};
    use crate::rules::native_processing::UrbanTypeKind;
    let feet = |names: &[String], kind| {
        names
            .iter()
            .map(|name| UrbanFoot {
                name: name.clone(),
                known: processed.registers_urban_type(kind, name),
            })
            .collect()
    };
    UrbanCatalog {
        structures: settings
            .urban_structures
            .iter()
            .map(|name| UrbanStructure {
                name: name.clone(),
                footprint: processed
                    .registers_urban_type(UrbanTypeKind::Building, name)
                    .then(|| footprint_for(art, name)),
            })
            .collect(),
        infantry: feet(&settings.urban_infantry, UrbanTypeKind::Infantry),
        vehicles: feet(&settings.urban_vehicles, UrbanTypeKind::Vehicle),
        ..Default::default()
    }
}

fn footprint_for(art: &IniFile, name: &str) -> Vec<(i16, i16)> {

    let id = read_foundation(art.section_or_empty(name), 0);
    let foundation = FOUNDATION_TABLE[usize::from(id)];
    let (width, height) = (foundation.width, foundation.height);
    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
    for dy in 0..height {
        for dx in 0..width {
            cells.push((dx as i16, dy as i16));
        }
    }
    cells
}
