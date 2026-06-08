use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::TargetKind;
use crate::sim::movement::FacingClass;
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

fn rules(input: &Value) -> RuleSet {
    let flag = |key: &str| {
        if input[key].as_bool().unwrap_or(false) {
            "yes"
        } else {
            "no"
        }
    };
    let anim = input["turret_anim"].as_array().map_or((0, 0), |pair| {
        (pair[0].as_i64().unwrap(), pair[1].as_i64().unwrap())
    });
    let target_foundation = input["target"]["foundation"].as_str().unwrap_or("1x1");
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nGuardAreaTargetingDelay=36\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=BLD\n1=TGT\n\
         [BLD]\nStrength=500\nFoundation={}\nTurret={}\nTurretAnimIsVoxel={}\n\
         TurretAnimX={}\nTurretAnimY={}\n\
         [TGT]\nStrength=500\nFoundation={target_foundation}\n",
        input["foundation"].as_str().unwrap(),
        flag("turret"),
        flag("voxel"),
        anim.0,
        anim.1,
    )))
    .expect("rules");
    let art = input["pixel_offset"]
        .as_array()
        .map_or(String::new(), |pair| {
            format!(
                "[BLD]\nPrimaryFirePixelOffset={},{}\n",
                pair[0].as_i64().unwrap(),
                pair[1].as_i64().unwrap()
            )
        });
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(&art)));
    rules
}

fn place(sim: &mut Simulation, id: u64, kind: &str, category: EntityCategory, at: &Value) {
    let (x, y) = (at[0].as_i64().unwrap(), at[1].as_i64().unwrap());
    let mut entity =
        GameEntity::test_default(id, kind, "Americans", (x / 256) as u16, (y / 256) as u16);
    entity.set_type_ref_for_test(sim.intern(kind));
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_category_for_test(category);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(x % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(y % 256));
    sim.substrate.entities.insert(entity);
}

fn native_coord(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
        value[2].as_i64().unwrap() as i32,
    )
}

fn voxel_row<'a>(native: &'a Value, name: &str) -> &'a Value {
    native["voxel_flh"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == name)
        .unwrap_or_else(|| panic!("missing native voxel_flh row {name}"))
}

fn triple(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| value[axis].as_i64().unwrap() as i32)
}

fn pair(value: &Value) -> [i32; 2] {
    std::array::from_fn(|axis| value[axis].as_i64().unwrap() as i32)
}

fn voxel_rules_with(input: &Value, primary: Option<&str>) -> RuleSet {
    let flag = |key: &str| {
        if input[key].as_i64().unwrap_or(0) != 0 {
            "yes"
        } else {
            "no"
        }
    };
    let pair = |key: &str| {
        let value = input[key].as_array().unwrap();
        format!("{},{}", value[0], value[1])
    };
    let triple_text = |key: &str| {
        input[key]
            .as_array()
            .map_or(String::from("0,0,0"), |value| {
                format!("{},{},{}", value[0], value[1], value[2])
            })
    };
    let burst = input["weapon_burst"].as_i64().unwrap_or(1);
    let (primary_key, primary_section) = match primary {
        Some(name) => (
            format!("Primary={name}\n"),
            format!(
                "[{name}]\nIsLaser=yes\nIsHouseColor=yes\nLaserDuration=15\n\
             Damage=1\nBurst={burst}\n"
            ),
        ),
        None => (String::new(), String::new()),
    };
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[BuildingTypes]\n0=BLD\n\
         [BLD]\nStrength=500\nTurret=yes\nTurretAnimIsVoxel={}\n\
         TurretAnimX={}\nTurretAnimY={}\nBarrelAnimIsVoxel={}\n\
         VoxelBarrelOffsetToPitchPivotPoint={}\n\
         VoxelBarrelOffsetToRotatePivotPoint={}\n\
         VoxelBarrelOffsetToBuildingPivotPoint={}\n\
         VoxelBarrelOffsetToBarrelEnd={}\n{primary_key}{primary_section}",
            flag("turret_anim_is_voxel"),
            input["turret_anim_x"].as_i64().unwrap(),
            input["turret_anim_y"].as_i64().unwrap(),
            flag("barrel_anim_is_voxel"),
            triple_text("voxel_barrel_pitch_pivot"),
            triple_text("voxel_barrel_rotate_pivot"),
            triple_text("voxel_barrel_building_pivot"),
            triple_text("voxel_barrel_end"),
        )),
        &IniFile::from_str(&format!(
            "[BLD]\nPrimaryFirePixelOffset={}\nPrimaryFireDualOffset={}\n\
         PrimaryFireFLH={}\nSecondaryFireFLH={}\n",
            pair("primary_pixel_offset"),
            flag("primary_dual"),
            triple_text("primary_flh"),
            triple_text("secondary_flh"),
        )),
    )
    .unwrap();
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(&format!(
        "[BLD]\nPrimaryFirePixelOffset={}\nPrimaryFireDualOffset={}\n\
         PrimaryFireFLH={}\nSecondaryFireFLH={}\n",
        pair("primary_pixel_offset"),
        flag("primary_dual"),
        triple_text("primary_flh"),
        triple_text("secondary_flh"),
    ))));
    rules
}

fn voxel_rules(input: &Value) -> RuleSet {
    voxel_rules_with(input, None)
}
