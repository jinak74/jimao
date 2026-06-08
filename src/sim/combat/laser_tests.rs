use super::laser::{self, LaserBirth, LaserColor};
use super::{TargetKind, WeaponSlot};
use crate::map::entities::EntityCategory;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::timer::CdTimer;
use crate::sim::world::{DelayedFire, PendingBuildingFire};
use crate::sim::world::{LifecycleOutput, Simulation, TickLane};
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| value[axis].as_i64().unwrap() as i32)
}

fn coordinate(value: &Value) -> ProjectileCoord {
    let [x, y, z] = xyz(value);
    ProjectileCoord::new(x, y, z)
}

fn values_or(value: &Value, fallback: [i32; 3]) -> [i32; 3] {
    if value.is_array() {
        xyz(value)
    } else {
        fallback
    }
}

fn weapon_ini(name: &str, input: &Value) -> String {
    let is_laser = input["is_laser"].as_bool().unwrap_or(true);
    let house = input["house_color"].as_bool().unwrap_or(true);
    let single = input["single_color"].as_bool().unwrap_or(false);
    let big = input["big_laser"].as_bool().unwrap_or(false);
    let duration = input["duration_byte"].as_i64().unwrap_or(15);
    let [r, g, b] = values_or(&input["inner"], [100, 120, 140]);
    let [or, og, ob] = values_or(&input["outer"], [10, 20, 30]);
    let [sr, sg, sb] = values_or(&input["spread"], [0, 0, 0]);
    let thickness = input["laser_thickness"]
        .as_i64()
        .map_or_else(String::new, |value| format!("LaserThickness={value}\n"));
    format!(
        "[{name}]\nIsLaser={is_laser}\nIsHouseColor={house}\nIsSingleColor={single}\nIsBigLaser={big}\n\
         LaserDuration={duration}\nLaserInnerColor={r},{g},{b}\n\
         LaserOuterColor={or},{og},{ob}\nLaserOuterSpread={sr},{sg},{sb}\n{thickness}"
    )
}

fn fixture_rules(input: &Value) -> RuleSet {
    let support_duration = input["rules"]["duration"].as_i64().unwrap_or(15);
    let selected = weapon_ini("LaserProbe", input);
    let (primary, current) = if input["current_weapon"].is_object() {
        (
            "CurrentProbe",
            weapon_ini("CurrentProbe", &input["current_weapon"]),
        )
    } else {
        ("LaserProbe", String::new())
    };
    let rules_ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPrismType=ATESLA\nPrismSupportDuration={support_duration}\nPrismSupportDelay=45\n\
         [VehicleTypes]\n0=UNIT\n1=TARGET\n[InfantryTypes]\n0=INF\n\
         [BuildingTypes]\n0=ATESLA\n1=OTHER\n2=GAPOWR\n\
         [ATESLA]\nImage=GAPRIS\nStrength=600\nTurret=no\nPrimary={primary}\nSecondary=LaserProbe\n\
         [OTHER]\nImage=OTHERART\nStrength=600\nTurret=no\nPrimary={primary}\nSecondary=LaserProbe\n\
         [GAPOWR]\nStrength=750\n\
         [UNIT]\nImage=UNITART\nStrength=600\nPrimary=LaserProbe\n\
         [INF]\nStrength=125\nPrimary=LaserProbe\n\
         [TARGET]\nStrength=1000\n{selected}{current}"
    ));
    let art_ini = IniFile::from_str(
        "[GAPRIS]\nFoundation=1x1\nPrimaryFirePixelOffset=0,-4\n\
         PrimaryFireDualOffset=yes\nPrimaryFireFLH=0,0,378\n\
         [OTHERART]\nFoundation=1x1\nPrimaryFirePixelOffset=0,-4\n\
         [GAPOWR]\nFoundation=2x2\n[UNITART]\nPrimaryFireFLH=0,0,0\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    rules
}

fn place(sim: &mut Simulation, id: u64, kind: &str, category: EntityCategory, at: [i32; 3]) {
    let mut entity = GameEntity::test_default(
        id,
        kind,
        "Americans",
        (at[0] / 256) as u16,
        (at[1] / 256) as u16,
    );
    entity.set_type_ref_for_test(sim.intern(kind));
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_category_for_test(category);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(at[0] % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(at[1] % 256));
    entity.position.set_exact_z_leptons_for_test(Some(at[2]));
    entity
        .seldom
        .type_facts
        .set_foundation_for_test(if kind == "GAPOWR" { "2x2" } else { "1x1" }.into());
    sim.substrate.entities.insert(entity);
}

fn assert_birth(actual: LaserBirth, expected: &Value, name: &str, rules: &RuleSet) {
    assert_eq!(
        actual.frame,
        expected["timer_start"].as_i64().unwrap() as i32,
        "{name} frame"
    );
    assert_eq!(
        actual.from,
        coordinate(&expected["source"]),
        "{name} source"
    );
    assert_eq!(actual.to, coordinate(&expected["target"]), "{name} target");
    assert_eq!(
        actual.z_adjust,
        expected["z_adjust"].as_i64().unwrap() as i32,
        "{name} Z adjustment"
    );
    assert_eq!(
        actual.duration,
        expected["duration"].as_i64().unwrap() as i32,
        "{name} duration"
    );

    if !rules.ares() {
        assert_eq!(
            actual.width,
            expected["width"].as_i64().unwrap() as i32,
            "{name} width"
        );
        assert_eq!(
            actual.supported,
            expected["supported"] == 1,
            "{name} support flag"
        );
    }
}

#[test]
fn an_infantry_house_color_laser_is_two_wide() {
    for (house_color, width) in [(true, 2), (false, 1)] {
        let rules = fixture_rules(&json!({ "house_color": house_color }));
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(200);
        place(
            &mut sim,
            1,
            "INF",
            EntityCategory::Infantry,
            [3200, 3200, 0],
        );
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
        laser::fired(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &rules,
            1,
            TargetKind::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            0,
        );
        let widths = sim
            .lifecycle_outputs
            .iter()
            .filter_map(|output| match output {
                LifecycleOutput::LaserCreated(birth) => Some(birth.width),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(widths, [width], "house colour {house_color}");
    }
}

#[test]
fn ares_laser_thickness_sets_the_fire_at_and_spawn_laser_widths() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let fire = |kind: &str, category, input: Value| {
        let rules = fixture_rules(&input);
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(200);
        place(&mut sim, 1, kind, category, [3200, 3200, 0]);
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
        laser::fired(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &rules,
            1,
            TargetKind::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            0,
        );
        sim.lifecycle_outputs
            .iter()
            .find_map(|output| match output {
                LifecycleOutput::LaserCreated(birth) => Some((birth.width, birth.supported)),
                _ => None,
            })
    };
    let infantry = EntityCategory::Infantry;
    let building = EntityCategory::Structure;
    assert_eq!(
        fire("INF", infantry, json!({ "house_color": false })),
        Some((2, false))
    );
    assert_eq!(fire("OTHER", building, json!({})), Some((3, false)));
    assert_eq!(
        fire("INF", infantry, json!({ "laser_thickness": 5 })),
        Some((5, true))
    );
    assert_eq!(
        fire("OTHER", building, json!({ "laser_thickness": 5 })),
        Some((5, false))
    );

    let rules = fixture_rules(&json!({ "laser_thickness": 5 }));
    let mut sim = Simulation::new();
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [1280, 1280, 0]);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [1536, 1280, 0]);
    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        Some(ProjectileCoord::new(1280, 1280, 0)),
    )
    .unwrap();
    assert_eq!((birth.width, birth.supported), (5, false));
}

#[cfg(feature = "phobos")]
#[test]
fn stock_single_color_laser_keeps_only_the_inner_colour() {
    fn birth(
        house_color: bool,
        single_color: bool,
    ) -> (LaserColor, crate::sim::intern::InternedId) {
        let rules = fixture_rules(&json!({
            "house_color": house_color,
            "single_color": single_color,
            "inner": [11, 22, 33],
            "outer": [44, 55, 66],
            "spread": [7, 8, 9],
        }));
        let mut sim = Simulation::new();
        place(&mut sim, 1, "UNIT", EntityCategory::Unit, [1280, 1280, 0]);
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [1536, 1280, 0]);
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        let birth = *laser::create(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &rules,
            1,
            crate::sim::projectile::ProjectileTarget::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            Some(ProjectileCoord::new(1280, 1280, 0)),
        )
        .unwrap();
        (birth.color, owner)
    }

    assert_eq!(
        birth(false, true).0,
        LaserColor::Explicit {
            inner: [11, 22, 33],
            outer: [0; 3],
            spread: [0; 3]
        }
    );
    assert_eq!(
        birth(false, false).0,
        LaserColor::Explicit {
            inner: [11, 22, 33],
            outer: [44, 55, 66],
            spread: [7, 8, 9]
        }
    );
    let (color, owner) = birth(true, true);
    assert_eq!(color, LaserColor::House(owner));
}
