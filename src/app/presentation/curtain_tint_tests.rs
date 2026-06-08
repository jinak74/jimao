use super::*;
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::map::entities::EntityCategory;
use crate::render::palette_light::PaletteLight;
use crate::render::tactical_draw_plan::{BlitPolicy, SpriteEncoding};
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
use crate::sim::timer::CdTimer;
use serde_json::Value;

#[cfg(not(feature = "phobos"))]
const RETAIL_COLOR_ADD: &str = "[ColorAdd]\nNone=0,0,0\nStrongRed=31,0,0\nStrongGreen=0,63,0\n\
    StrongBlue=0,0,31\nHighRed=24,0,0\nHighGreen=0,56,0\nHighBlue=0,0,24\n\
    BrightWhite=31,63,31\nLowWhite=7,7,7\nHighWhite=24,56,24\nMidWhite=14,28,14\n\
    Purple=15,0,15\nHighYellow=24,56,0\nTopYellow=16,32,0\n";
const TINT: [f32; 3] = [0.6, 0.9, 1.2];

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn timer(value: &Value) -> CdTimer {
    CdTimer::from_raw(int(&value[0]), int(&value[1]))
}

fn curtained(row: &Value) -> GameEntity {
    let category = match row["kind"].as_str() {
        Some("unit") => EntityCategory::Unit,
        Some("aircraft") => EntityCategory::Aircraft,
        _ => EntityCategory::Structure,
    };
    let mut entity =
        GameEntity::test_default_of_category(1, "GAPOWR", "Americans", 10, 10, category);
    entity.flashing.start(int(&row["flash"]));
    entity.invulnerability = Some(InvulnerabilityState::with_tint(
        timer(&row["curtain"]),
        InvulnKind::ForceShield,
        u8::try_from(int(&row["stage"])).unwrap(),
        timer(&row["tint"]),
    ));
    if !row["airstrike"].is_null() {
        entity.seldom.airstrike.set_test_link(Some(99));
    }
    entity
}

#[cfg(not(feature = "phobos"))]
fn shielded(row: &Value) -> GameEntity {
    let mut entity = GameEntity::test_default_of_category(
        1,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    let kind = if int(&row["shielded"]) == 1 {
        InvulnKind::ForceShield
    } else {
        InvulnKind::IronCurtain
    };
    entity.invulnerability = Some(InvulnerabilityState::new(timer(&row["curtain"]), kind));
    if !row["airstrike"].is_null() {
        entity.seldom.airstrike.set_test_link(Some(99));
    }
    entity
}

#[cfg(not(feature = "phobos"))]
fn rules(force_color: i32) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "{RETAIL_COLOR_ADD}[AudioVisual]\nForceShieldColor={force_color}\nLaserTargetColor=4\n"
    ));
    RuleSet::from_ini(&ini).unwrap()
}

#[cfg(feature = "phobos")]
#[test]
fn airstrike_tint_uses_the_strike_owner_types_laser_target_color() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[ColorAdd]\nNone=0,0,0\nStrongRed=31,0,0\nDarkRed=24,0,0\n\
         [AudioVisual]\nLaserTargetColor=2\n\
         [InfantryTypes]\n0=BORIS\n1=PLAIN\n[BORIS]\nLaserTargetColor=1\n[PLAIN]\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let boris_type = sim.interner_mut_for_test().intern("BORIS");
    let plain_type = sim.interner_mut_for_test().intern("PLAIN");
    let power_type = sim.interner_mut_for_test().intern("GAPOWR");
    let mut owner = GameEntity::test_default(1, "BORIS", "Americans", 10, 10);
    owner.set_type_ref_for_test(boris_type);
    let mut target = GameEntity::test_default_of_category(
        2,
        "GAPOWR",
        "Russians",
        12,
        10,
        EntityCategory::Structure,
    );
    target.set_type_ref_for_test(power_type);
    target.seldom.airstrike.set_test_link(Some(1));
    sim.entities_mut_for_test().insert(owner);
    sim.entities_mut_for_test().insert(target);
    let word = |sim: &Simulation| {
        shp_colour_word(
            &crate::app::presentation::frame::ObjectRecord::of_test_sim(sim, &rules, 2),
            sim,
            &rules,
            || false,
        )
    };
    assert_eq!(word(&sim), 0xF800);
    sim.entity_mut_for_test(1)
        .unwrap()
        .set_type_ref_for_test(plain_type);
    assert_eq!(
        word(&sim),
        24 << 11,
        "an owner type without the key takes the global"
    );
}
