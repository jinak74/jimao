use std::collections::{BTreeSet, HashSet};

use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;

#[derive(Debug, Default)]
pub(crate) struct AnimDemand {

    pub(crate) match_types: Option<HashSet<String>>,

    pub(crate) live: BTreeSet<String>,
}

impl AnimDemand {

    pub(crate) fn collect(
        sim: &crate::sim::world::Simulation,
        rules: Option<&RuleSet>,
        deploy_targets: &mut Vec<&str>,
    ) -> Self {
        let interner = sim.interner();
        let live = sim
            .anims()
            .map(|(_, anim)| interner.resolve(anim.type_id()).to_string())
            .collect();
        let Some(rules) = rules else {
            return Self {
                match_types: None,
                live,
            };
        };
        let match_types = sim_match_object_types(sim, rules);
        deploy_targets.retain(|target| {
            crate::util::native_string::contains_ascii_upper(target, &match_types)
                || !building_drawn_from_pictures(rules, target)
        });
        Self {
            match_types: Some(match_types),
            live,
        }
    }
}

pub(crate) fn sim_match_object_types(
    sim: &crate::sim::world::Simulation,
    rules: &RuleSet,
) -> HashSet<String> {
    let interner = sim.interner();
    let countries = sim
        .houses()
        .values()
        .map(|house| interner.resolve(house.house_type_id()));
    let present = sim
        .entities()
        .values()
        .map(|entity| interner.resolve(entity.type_ref()));
    match_object_types(rules, countries, present)
}

pub(crate) fn keeps_rubble(
    type_id: &str,
    art: &crate::rules::building_rubble::RubbleArt,
    match_types: Option<&HashSet<String>>,
) -> bool {
    art.picture.is_none() || match_types.is_none_or(|types| types.contains(type_id))
}

pub(crate) fn match_object_types<'a>(
    rules: &RuleSet,
    countries: impl IntoIterator<Item = &'a str>,
    present: impl IntoIterator<Item = &'a str>,
) -> HashSet<String> {
    let owners = countries.into_iter().fold(0u32, |mask, country| {
        mask | rules.country_owner_mask(country)
    });
    let mut types: HashSet<String> = present
        .into_iter()
        .filter(|id| !id.is_empty())
        .map(str::to_ascii_uppercase)
        .collect();
    types.extend(
        rules
            .all_objects()
            .filter(|object| object.tech_level >= 0 && object.owner_mask(rules) & owners != 0)
            .map(|object| object.id.to_ascii_uppercase()),
    );
    let mut pending: Vec<String> = types.iter().cloned().collect();
    while let Some(id) = pending.pop() {
        let Some(object) = rules.object(&id) else {
            continue;
        };
        for next in [&object.deploys_into, &object.undeploys_into, &object.spawns]
            .into_iter()
            .flatten()
        {
            let next = next.to_ascii_uppercase();
            if !next.is_empty() && types.insert(next.clone()) {
                pending.push(next);
            }
        }
    }
    types
}

fn push_anim_name(owned: &mut Vec<String>, name: &str) {
    if !name.is_empty() {
        owned.push(name.to_ascii_uppercase());
    }
}

pub(crate) fn object_anim_names(rules: &RuleSet, object: &ObjectType) -> Vec<String> {
    let mut owned = Vec::new();
    for name in object
        .explosion_anims
        .iter()
        .chain(&object.destroy_anims)
        .chain(&object.debris_anims)
        .chain(&object.deploying_anim)
        .chain(&object.dead_bodies)
        .map(String::as_str)
    {
        push_anim_name(&mut owned, name);
    }
    if let Some(name) = object.aircraft_trailer().animation() {
        push_anim_name(&mut owned, name);
    }
    let weapons = object
        .weapon_list
        .iter()
        .chain(&object.elite_weapon_list)
        .flatten()
        .chain(&object.occupy_weapon)
        .chain(&object.elite_occupy_weapon)
        .filter_map(|id| rules.weapon(id));
    for weapon in weapons {
        for name in weapon
            .anim
            .iter()
            .chain(&weapon.occupant_anim)
            .chain(&weapon.assault_anim)
            .map(String::as_str)
        {
            push_anim_name(&mut owned, name);
        }
        if let Some(warhead) = rules.weapon_warhead(weapon) {
            for name in warhead.anim_list.iter().map(String::as_str) {
                push_anim_name(&mut owned, name);
            }
        }
        if let Some(trailer) = rules
            .weapon_projectile(weapon)
            .and_then(|projectile| projectile.trailer.as_deref())
        {
            push_anim_name(&mut owned, trailer);
        }
    }
    let art = rules
        .art()
        .resolve_metadata_entry(&object.id, &object.image);
    let turret = crate::rules::art_data::shp_turret_anim_config(object);
    let rows = art
        .into_iter()
        .flat_map(|entry| entry.building_anims.iter())
        .chain(turret.iter());
    for row in rows {
        push_anim_name(&mut owned, &row.anim_type);
        for variant in [&row.damaged_variant, &row.garrisoned_variant]
            .into_iter()
            .flatten()
        {
            push_anim_name(&mut owned, &variant.anim_type);
        }
    }
    owned.sort_unstable();
    owned.dedup();
    owned
}

pub(crate) fn building_drawn_from_pictures(rules: &RuleSet, type_id: &str) -> bool {
    let art = rules.art();
    let Some(object) = rules.object(type_id) else {
        return false;
    };
    if crate::render::sprite_atlas::object_picture(art, rules, type_id).is_none()
        || crate::render::sprite_atlas::buildup_picture(art, Some(rules), type_id).is_none()
    {
        return false;
    }
    let entry = art.resolve_metadata_entry(type_id, &object.image);
    let turret = crate::rules::art_data::shp_turret_anim_config(object);
    entry
        .into_iter()
        .flat_map(|entry| entry.building_anims.iter())
        .chain(turret.iter())
        .flat_map(|row| {
            std::iter::once(row.anim_type.as_str()).chain(
                [&row.damaged_variant, &row.garrisoned_variant]
                    .into_iter()
                    .flatten()
                    .map(|variant| variant.anim_type.as_str()),
            )
        })
        .filter(|name| !name.is_empty())
        .all(|name| art.declares_picture(name))
}

pub(crate) fn deferred_anims(
    rules: &RuleSet,
    match_types: &HashSet<String>,
    eager: impl Fn(&str) -> bool,
) -> HashSet<String> {
    let mut outside: HashSet<String> = HashSet::new();
    let mut inside: HashSet<String> = HashSet::new();
    for object in rules.all_objects() {
        let names = object_anim_names(rules, object);
        if crate::util::native_string::contains_ascii_upper(&object.id, match_types) {
            inside.extend(names);
        } else {
            outside.extend(names);
        }
    }
    let general = &rules.general;
    inside.extend(
        general
            .infantry_death_anims
            .iter()
            .flatten()
            .chain(&general.dead_bodies)
            .chain(&general.on_fire)
            .chain(&general.metallic_debris)
            .chain(general.damage_fire_types.iter().map(|fire| &fire.name))
            .map(|name| name.to_ascii_uppercase()),
    );
    let art = rules.art();
    outside.retain(|name| !inside.contains(name) && art.declares_picture(name) && !eager(name));
    outside
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn rules_with_art(ini: &str, art: &str) -> RuleSet {
        use crate::rules::ini_parser::IniFile;
        let mut rules = RuleSet::from_ini(&IniFile::from_str(ini)).expect("rules parse");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(art),
        ));
        rules
    }

    fn rules(ini: &str) -> RuleSet {
        rules_with_art(ini, PICTURE_ANIMS)
    }

    const PICTURE_ANIMS: &str = "\
[GUNFIRE]\nPicture=GUNFIRE.png\n\n\
[TESLAFX]\nPicture=TESLAFX.png\n\n\
[TANKBOOM]\nPicture=TANKBOOM.png\n\n\
[SHAREDBOOM]\nPicture=SHAREDBOOM.png\n\n\
[HOSPBOOM]\nPicture=HOSPBOOM.png\n";

    const TWO_SIDES: &str = "\
[Countries]\n0=Americans\n1=Russians\n\n\
[Americans]\nSide=GDI\n\n\
[Russians]\nSide=Nod\n\n\
[InfantryTypes]\n\n\
[VehicleTypes]\n0=MTNK\n1=HTNK\n2=AMCV\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GACNST\n1=CAHOSP\n\n\
[Animations]\n0=GUNFIRE\n1=TESLAFX\n2=TANKBOOM\n3=SHAREDBOOM\n4=HOSPBOOM\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nTechLevel=2\nOwner=Americans\nPrimary=Cannon\nExplosion=TANKBOOM,SHAREDBOOM\n\n\
[HTNK]\nStrength=600\nArmor=heavy\nSpeed=4\nTechLevel=2\nOwner=Russians\nPrimary=Tesla\nExplosion=SHAREDBOOM\n\n\
[AMCV]\nStrength=1000\nArmor=heavy\nSpeed=4\nTechLevel=-1\nOwner=Americans\nDeploysInto=GACNST\n\n\
[GACNST]\nStrength=1000\nArmor=wood\nTechLevel=-1\nOwner=Americans\nUndeploysInto=AMCV\n\n\
[CAHOSP]\nStrength=800\nArmor=wood\nTechLevel=-1\nExplosion=HOSPBOOM\n\n\
[Cannon]\nDamage=60\nWarhead=AP\nAnim=GUNFIRE\n\n\
[Tesla]\nDamage=100\nWarhead=Elec\nAnim=TESLAFX\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\n\
[Elec]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

    #[test]
    fn match_types_are_the_houses_buildables_the_map_and_their_deploy_targets() {
        let rules = rules(TWO_SIDES);
        let types = match_object_types(&rules, ["Americans"], ["AMCV"]);
        assert!(types.contains("MTNK"), "the house's buildable tank");
        assert!(types.contains("AMCV"), "the map's MCV");
        assert!(types.contains("GACNST"), "the MCV's deploy target");
        assert!(!types.contains("HTNK"), "the other country's tank");
        assert!(!types.contains("CAHOSP"), "no house owns the hospital");
        let both = match_object_types(&rules, ["Americans", "Russians"], ["CAHOSP"]);
        assert!(both.contains("HTNK") && both.contains("CAHOSP"));
    }

    #[test]
    fn an_object_names_its_weapons_warheads_and_death_anims() {
        let rules = rules(TWO_SIDES);
        let tank = rules.object("MTNK").expect("MTNK");
        let names = object_anim_names(&rules, tank);
        for name in ["GUNFIRE", "TANKBOOM", "SHAREDBOOM"] {
            assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
        }
        assert!(!names.iter().any(|n| n == "TESLAFX"));
    }

    #[test]
    fn only_anims_outside_types_alone_name_are_deferred() {
        let rules = rules(TWO_SIDES);
        let types = match_object_types(&rules, ["Americans"], ["AMCV"]);
        let deferred = deferred_anims(&rules, &types, |_| false);
        assert!(
            deferred.contains("TESLAFX"),
            "only the other side's tank fires it"
        );
        assert!(deferred.contains("HOSPBOOM"), "no hospital in this match");
        assert!(!deferred.contains("GUNFIRE"), "a match type fires it");
        assert!(
            !deferred.contains("SHAREDBOOM"),
            "an outside type names it, but so does a match type"
        );
        assert!(!deferred.contains("TANKBOOM"));
    }

    #[test]
    fn an_eager_anim_is_never_deferred() {
        let rules = rules(TWO_SIDES);
        let types = match_object_types(&rules, ["Americans"], ["AMCV"]);
        let deferred = deferred_anims(&rules, &types, |name| name == "TESLAFX");
        assert!(!deferred.contains("TESLAFX"));
        assert!(deferred.contains("HOSPBOOM"));
    }

    #[test]
    fn a_match_of_every_country_defers_only_unowned_types_anims() {
        let rules = rules(TWO_SIDES);
        let types = match_object_types(&rules, ["Americans", "Russians"], []);
        let deferred = deferred_anims(&rules, &types, |_| false);
        assert!(
            deferred.contains("HOSPBOOM"),
            "the hospital is on no map and owned by no country"
        );
        for fired in ["GUNFIRE", "TESLAFX", "TANKBOOM", "SHAREDBOOM"] {
            assert!(!deferred.contains(fired), "{fired} is a match type's");
        }
    }

    #[test]
    fn an_anim_drawn_from_its_shp_is_never_deferred() {

        let rules = rules_with_art(TWO_SIDES, "[TESLAFX]\nRate=100\n");
        let types = match_object_types(&rules, ["Americans"], ["AMCV"]);
        assert!(deferred_anims(&rules, &types, |_| false).is_empty());

        let rules = rules_with_art(TWO_SIDES, "[HOSPBOOM]\nPicture=HOSPBOOM.png\n");
        let deferred = deferred_anims(&rules, &types, |_| false);
        assert_eq!(
            deferred.into_iter().collect::<Vec<_>>(),
            ["HOSPBOOM"],
            "TESLAFX is an SHP"
        );
    }

    #[test]
    fn a_building_is_drawn_from_pictures_only_when_all_its_frames_are() {
        let shp = rules_with_art(TWO_SIDES, "[GACNST]\nBuildup=GACNSTMK\n");
        assert!(
            !building_drawn_from_pictures(&shp, "GACNST"),
            "an SHP building stays in the map-load plan"
        );
        let picture = rules_with_art(
            TWO_SIDES,
            "[GACNST]\nPicture=GACNST.png\nBuildup=GACNSTMK\n",
        );
        assert!(building_drawn_from_pictures(&picture, "GACNST"));
        let no_buildup_picture = rules_with_art(TWO_SIDES, "[GACNST]\nPicture=GACNST.png\n");
        assert!(
            !building_drawn_from_pictures(&no_buildup_picture, "GACNST"),
            "its make frames come from the SHP"
        );
        let shp_anim = rules_with_art(
            TWO_SIDES,
            "[GACNST]\nPicture=GACNST.png\nBuildup=GACNSTMK\nActiveAnim=GACNST_A\n\n\
             [GACNST_A]\nRate=100\n",
        );
        assert!(
            !building_drawn_from_pictures(&shp_anim, "GACNST"),
            "its building animation is an SHP"
        );
        let picture_anim = rules_with_art(
            TWO_SIDES,
            "[GACNST]\nPicture=GACNST.png\nBuildup=GACNSTMK\nActiveAnim=GACNST_A\n\n\
             [GACNST_A]\nPicture=GACNST_A.png\n",
        );
        assert!(building_drawn_from_pictures(&picture_anim, "GACNST"));
    }

    #[test]
    fn every_shp_rubble_is_kept_and_picture_rubble_for_the_match_alone() {
        let shp = crate::rules::building_rubble::RubbleArt {
            shp: "CAHOSP.SHP".into(),
            body_frame: 3,
            shadow_frame: 7,
            picture: None,
        };
        let picture = crate::rules::building_rubble::RubbleArt {
            shp: "CAHOSP.png".into(),
            picture: Some(crate::rules::art_data::PictureDecl {
                file: "CAHOSP.png".into(),
                size: None,
            }),
            ..shp.clone()
        };
        let types = HashSet::from(["GACNST".to_owned()]);
        assert!(keeps_rubble("CAHOSP", &shp, Some(&types)), "an SHP rubble");
        assert!(!keeps_rubble("CAHOSP", &picture, Some(&types)));
        assert!(keeps_rubble("GACNST", &picture, Some(&types)));
        assert!(keeps_rubble("CAHOSP", &picture, None));
    }
}
