use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::{
    art_data::ArtRegistry, foundation::FOUNDATION_TABLE, ini_parser::IniFile, ruleset::RuleSet,
};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use crate::sim::{
    components::NavTargetRef, game_entity::GameEntity, intern::test_interner,
    snapshot::GameSnapshot, world::Simulation,
};
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

fn coord(v: &Value) -> DriveCoord {
    DriveCoord {
        x: v[0].as_i64().unwrap() as i32,
        y: v[1].as_i64().unwrap() as i32,
        z: v[2].as_i64().unwrap() as i32,
    }
}

fn center(mut c: DriveCoord, foundation: usize) -> DriveCoord {

    let f = FOUNDATION_TABLE[foundation];
    c.x = c.x.wrapping_add((i32::from(f.width) - 1) * 128);
    c.y = c.y.wrapping_add((i32::from(f.height) - 1) * 128);
    c
}

fn rules(input: &Value) -> RuleSet {
    let mut ini = format!(
        "[BuildingTypes]\n0=BUILDING\n[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=ENGI\n[ENGI]\nEngineer=yes\nStrength=100\nSpeed=4\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n[MTNK]\nStrength=100\nSpeed=0\n[BUILDING]\nCapturable=yes\nStrength=500\nNumberOfDocks={}\n",
        input["count"].as_i64().unwrap_or(1)
    );
    for flag in input["flags"].as_array().into_iter().flatten() {
        let key = match flag.as_str().unwrap() {
            "repair" => "UnitRepair",
            "helipad" => "Helipad",
            "bunker" => "Bunker",
            "refinery" => "Refinery",
            "weeder" => "Weeder",
            _ => panic!("unknown flag"),
        };
        ini.push_str(&format!("{key}=yes\n"));
    }
    let foundation = FOUNDATION_TABLE[input["foundation"].as_u64().unwrap_or(0) as usize].name;
    let mut art = format!("[BUILDING]\nFoundation={foundation}\n");
    for (i, offset) in input["offsets"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let c = coord(offset);
        art.push_str(&format!("DockingOffset{i}={},{},{}\n", c.x, c.y, c.z));
    }
    let ini = IniFile::from_str(&ini);
    let art = IniFile::from_str(&art);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

fn contacts(input: &Value) -> Contacts {
    let slots = input["contacts"].as_array().cloned().unwrap_or_default();
    let mut contacts = Contacts::with_capacity(slots.len());

    for (index, slot) in slots.iter().enumerate() {
        let id = if slot == 1 && !contacts.contains(1) {
            1
        } else {
            100 + index as u64
        };
        contacts.insert(id);
    }
    for (index, slot) in slots.iter().enumerate() {
        if slot == 0 {
            contacts.remove(100 + index as u64);
        }
    }
    contacts
}

fn position(entity: &mut GameEntity, c: DriveCoord) {
    entity.position.set_rx_for_test((c.x / 256) as u16);
    entity.position.set_ry_for_test((c.y / 256) as u16);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(c.x % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(c.y % 256));
    entity.position.set_exact_z_leptons_for_test(Some(c.z));
}
