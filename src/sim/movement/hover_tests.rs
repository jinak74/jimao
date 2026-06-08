use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;

fn bits(value: &serde_json::Value) -> NativeF64Bits {
    NativeF64Bits::from_bits(value.as_u64().expect("f64 bits"))
}

fn int(value: &serde_json::Value) -> i32 {
    value.as_i64().expect("integer") as i32
}

fn oracle_rules(name: &str) -> RuleSet {
    let [bob, boost, accel, brake, dampen] = match name {
        "constructor" => [
            0x403e_0000_0000_0000,
            0x3ff4_cccc_cccc_cccd,
            0x3f9e_b851_eb85_1eb8,
            0x3f9e_b851_eb85_1eb8,
            0x3fe9_9999_9999_999a,
        ],
        "retail" => [
            0x3fa4_7ae1_4000_0000,
            0x3ff8_0000_0000_0000,
            0x3f94_7ae1_4000_0000,
            0x3f9e_b851_e000_0000,
            0x3fd9_9999_9999_9999,
        ],
        other => panic!("rule set {other}"),
    }
    .map(NativeF64Bits::from_bits);
    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let general = &mut rules.general;
    general.hover_height = 120;
    general.hover_bob = bob;
    general.hover_boost = boost;
    general.hover_acceleration = accel;
    general.hover_brake = brake;
    general.hover_dampen = dampen;
    general.gravity = 6;
    rules
}

#[test]
fn hover_keys_read_the_constructor_defaults_and_retail_values() {
    let read = |rules: &RuleSet| {
        let general = &rules.general;
        (
            general.hover_height,
            general.hover_bob,
            general.hover_boost,
            general.hover_acceleration,
            general.hover_brake,
            general.hover_dampen,
        )
    };
    let expected = |name| read(&oracle_rules(name));
    assert_eq!(
        read(&RuleSet::from_ini(&IniFile::from_str("")).unwrap()),
        expected("constructor")
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert_eq!(read(&retail), expected("retail"));
    assert_eq!(retail.general.gravity, 6);
}

fn coord(value: &serde_json::Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

#[test]
fn infinite_hover_boost_ramps_toward_full_speed() {
    let infinite = RuleSet::from_ini(&IniFile::from_str("[General]\nHoverBoost=1e999\n")).unwrap();
    let ordinary = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut boosted = HoverRuntime::moving_for_test(None, NativeF64Bits::ONE);
    let mut plain = boosted.clone();
    boosted.ramp_speed(true, &infinite);
    boosted.speed_request = NativeF64Bits::POSITIVE_ZERO;
    boosted.ramp_speed(true, &infinite);
    plain.ramp_speed(false, &ordinary);
    plain.ramp_speed(false, &ordinary);
    assert_eq!(boosted.speed_mult, infinite.general.hover_boost);
    assert_eq!(boosted.speed_current, plain.speed_current);
}

#[test]
fn infinite_hover_dampen_drives_the_spring_to_negative_infinity() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nHoverDampen=1e999\n")).unwrap();
    let mut hover = HoverRuntime::default();
    let height = rules.general.hover_height;
    hover.altitude_step(height, false, 1, 0, true, &rules);
    hover.altitude_step(height, false, 1, 1, true, &rules);
    assert_eq!(hover.bob_offset.bits(), f64::NEG_INFINITY.to_bits());
}

#[test]
fn infinite_hover_bob_leaves_the_foot_without_a_bob() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nHoverBob=1e999\n")).unwrap();
    let mut hover = HoverRuntime::default();
    let height = rules.general.hover_height;
    assert_eq!(
        hover.altitude_step(height, false, 1, 7, false, &rules),
        height
    );
}

#[test]
fn a_route_search_starts_at_the_cell_of_the_live_head() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::{DriveCoord, NavTargetRef};
    use crate::sim::movement::FindPathResult;
    use crate::sim::movement::movement_tick::FootPathRequest;
    use crate::sim::world::{FrameEffects, Simulation};

    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HOVR\n[HOVR]\nStrength=300\nArmor=heavy\nSpeed=8\n\
         MovementZone=Amphibious\nSpeedType=Hover\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .expect("hover rules");
    let mut sim = Simulation::with_seed(7);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let id = sim
        .spawn_object("HOVR", "Americans", 10, 10, 64, &rules)
        .expect("spawn hover");
    assert!(sim.set_unit_destination(
        id,
        NavTargetRef::cell(14, 10),
        &rules,
        true,
        &mut FrameEffects::default(),
    ));
    sim.process_hover_locomotor(id, &rules, None, &mut FrameEffects::default())
        .expect("first step");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .path_replay_mut()
        .set_directions_for_test(Vec::new());

    let request = FootPathRequest::track(
        &sim.substrate.entities,
        id,
        DriveCoord::cell(14, 10, 0),
        0,
        sim.playfield_bounds(),
    )
    .expect("live hover");
    let found = sim
        .foot_find_path(&request, &rules, None, &mut FrameEffects::default())
        .expect("searches");

    assert_ne!(found, FindPathResult::Failed);
    let directions = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .navigation
        .path_replay()
        .remaining_directions()
        .to_vec();
    assert_eq!(directions.len(), 3, "from the head at (11,10) to (14,10)");
}

#[test]
fn an_order_leaves_the_first_search_to_the_next_process() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::NavTargetRef;
    use crate::sim::world::{FrameEffects, Simulation};

    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HOVR\n[HOVR]\nStrength=300\nArmor=heavy\nSpeed=8\n\
         MovementZone=Amphibious\nSpeedType=Hover\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .expect("hover rules");
    let mut sim = Simulation::with_seed(7);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let id = sim
        .spawn_object("HOVR", "Americans", 10, 10, 64, &rules)
        .expect("spawn hover");

    assert!(sim.set_unit_destination(
        id,
        NavTargetRef::cell(14, 10),
        &rules,
        true,
        &mut FrameEffects::default(),
    ));

    let entity = sim.substrate.entities.get(id).unwrap();
    let hover = entity.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    assert_eq!(hover.head, None, "the order alone takes no step");
    assert!(
        entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty(),
        "and finds no route"
    );
    let frame = sim.session.binary_frame() as i32;
    assert!(
        entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame),
        "the setter's tail leaves the next Process free to search"
    );

    sim.process_hover_locomotor(id, &rules, None, &mut FrameEffects::default())
        .expect("hover process");

    let entity = sim.substrate.entities.get(id).unwrap();
    let hover = entity.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    let head = hover.head.expect("Process admitted the first cell");
    assert_eq!((head.x / 256, head.y / 256), (11, 10));
    assert_eq!(
        entity.navigation.path_replay().remaining_directions().len(),
        3,
        "ProcessMovement consumed the first of the four steps"
    );
}
