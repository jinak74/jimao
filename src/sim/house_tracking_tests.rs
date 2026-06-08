use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

const RULES: &str = "\
[InfantryTypes]
0=GI
1=GID
[VehicleTypes]
0=TANK
1=TANKI
2=TANKD
3=BOAT
4=TRANSPORT
5=HARV
[AircraftTypes]
0=PLANE
1=PLANED
[BuildingTypes]
0=BLDG
1=BLDGI
2=BLDGD
3=B1X1
4=BGAT
5=BOTHER
6=PAD
[GI]
Strength=100
[GID]
Strength=100
DontScore=yes
[TANK]
Strength=300
[TANKI]
Strength=300
Insignificant=yes
[TANKD]
Strength=300
DontScore=yes
[BOAT]
Strength=300
Naval=yes
[TRANSPORT]
Strength=300
Naval=yes
Passengers=3
[HARV]
Strength=300
ResourceGatherer=yes
[PLANE]
Strength=200
[PLANED]
Strength=200
DontScore=yes
[BLDG]
Strength=500
[BLDGI]
Strength=500
Insignificant=yes
[BLDGD]
Strength=500
DontScore=yes
[B1X1]
Strength=500
UndeploysInto=TANK
[BGAT]
Strength=500
UndeploysInto=HARV
[BOTHER]
Strength=500
UndeploysInto=TANK
[PAD]
Strength=500
Helipad=yes
NumberOfDocks=4
";

const ART: &str = "[BLDG]\nFoundation=2x2\n[BLDGI]\nFoundation=2x2\n\
    [BLDGD]\nFoundation=2x2\n[B1X1]\nFoundation=1x1\n\
    [BGAT]\nFoundation=2x2\n[BOTHER]\nFoundation=2x2\n[PAD]\nFoundation=2x2\n";

#[derive(serde::Deserialize)]
struct NativeTrackingCase {
    input: serde_json::Value,
    events: Vec<serde_json::Value>,
    counts: std::collections::BTreeMap<String, i32>,
}

fn fixture_type(case: &str) -> Option<&'static str> {
    Some(match case.split_once('_').map_or(case, |(_, kind)| kind) {
        "unit" => "TANK",
        "unit_insignificant" => "TANKI",
        "unit_dont_score" => "TANKD",
        "naval_no_passengers" => "BOAT",
        "naval_transport" => "TRANSPORT",
        "aircraft" => "PLANE",
        "aircraft_dont_score" => "PLANED",
        "building" => "BLDG",
        "building_insignificant" => "BLDGI",
        "building_dont_score" => "BLDGD",
        "building_1x1_undeployer" => "B1X1",
        "building_undeploys_to_gatherer" => "BGAT",
        "building_undeploys_to_other" => "BOTHER",
        "infantry" | "infantry_latched" | "infantry_byte_439" => "GI",
        "infantry_dont_score" => "GID",
        _ => return None,
    })
}

fn one_house() -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(RULES),
        &IniFile::from_str(ART),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(3);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(house, 0, None, true, 0, 10));
    (sim, rules, house)
}

#[test]
fn on_map_counts_follow_unlimbo_and_limbo() {
    let (mut sim, rules, house) = one_house();
    let kinds = [
        "TANK", "GI", "PLANE", "BLDG", "TANKD", "GID", "PLANED", "BLDGD",
    ];
    let ids: Vec<u64> = kinds
        .iter()
        .enumerate()
        .map(|(n, kind)| {
            sim.spawn_object_at_height(kind, "Americans", 10 + 4 * n as u16, 10, 0, 0, &rules)
                .unwrap_or_else(|| panic!("{kind} spawns"))
        })
        .collect();
    let bldg = sim.interner.get("BLDG").unwrap();
    let bldgd = sim.interner.get("BLDGD").unwrap();
    let tracking = sim.houses[&house].tracking();
    assert_eq!(
        tracking.active_for_test(),
        (2, 1, 1),
        "the DontScore unit is added"
    );
    assert_eq!(tracking.active_count(EntityCategory::Structure, bldg), 1);
    assert_eq!(tracking.active_count(EntityCategory::Structure, bldgd), 0);

    for id in ids {
        sim.uninit_with_rules(id, &rules);
    }
    let tracking = sim.houses[&house].tracking();
    assert_eq!(tracking.active_for_test(), (1, 0, 0), "but not removed");
    assert_eq!(tracking.active_count(EntityCategory::Structure, bldg), 0);
}

#[test]
fn change_owner_moves_the_counts() {
    let (mut sim, rules, first) = one_house();
    let second = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(second, 1, None, false, 0, 10));
    let on_map = sim
        .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let in_limbo = sim
        .spawn_object_limbo_at_height("TANK", "Americans", 14, 10, 0, 0, &rules)
        .unwrap();
    let counts = |sim: &Simulation, house| {
        let tracking = sim.houses[&house].tracking();
        (tracking.units_for_test(), tracking.active_for_test().0)
    };
    assert_eq!(counts(&sim, first), (2, 1));

    sim.change_owner(on_map, second);
    assert_eq!(
        (counts(&sim, first), counts(&sim, second)),
        ((1, 0), (1, 1))
    );
    sim.change_owner(in_limbo, second);
    assert_eq!(
        (counts(&sim, first), counts(&sim, second)),
        ((0, 0), (2, 1))
    );
}

#[test]
fn a_helipads_docks_follow_its_opening_capture_and_limbo() {
    let (mut sim, rules, first) = one_house();
    let second = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(second, 1, None, false, 0, 10));
    let docks = |sim: &Simulation| {
        (
            sim.houses[&first].tracking().airport_docks(),
            sim.houses[&second].tracking().airport_docks(),
        )
    };
    let pad = sim
        .spawn_object_at_height("PAD", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    assert_eq!(docks(&sim), (4, 0));
    let add_docks = |sim: &mut Simulation, house, docks| {
        sim.houses.get_mut(&house).unwrap().add_airport_docks(docks);
    };
    add_docks(&mut sim, first, -3);
    sim.change_owner_with_rules(
        pad,
        second,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(docks(&sim), (-3, 4));
    add_docks(&mut sim, second, -2);
    sim.uninit_with_rules(pad, &rules);
    assert_eq!(docks(&sim), (-3, 0));
}

#[test]
fn discarding_a_constructed_object_releases_its_tracking() {
    let (mut sim, rules, house) = one_house();
    let building = sim
        .spawn_object_limbo_at_height("BLDG", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let unit = sim
        .spawn_object_limbo_at_height("TANK", "Americans", 14, 10, 0, 0, &rules)
        .unwrap();
    let tracking = sim.houses[&house].tracking();
    assert_eq!((tracking.buildings(), tracking.units_for_test()), (1, 1));

    assert!(sim.discard_constructed_limbo(
        building,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.discard_constructed_limbo(
        unit,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let tracking = sim.houses[&house].tracking();
    assert_eq!((tracking.buildings(), tracking.units_for_test()), (0, 0));
    assert_eq!(tracking.active_for_test(), (0, 0, 0));
}

const VALUE_RULES: &str = "\
[Countries]
0=Americans
1=Russians
[Americans]
CostUnitsMult=0.5
[InfantryTypes]
0=GI
1=JUMP
[VehicleTypes]
0=TANK
1=TANKD
2=HOVER
3=CARRIER
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=BLDG
[GI]
Strength=100
Cost=200
[JUMP]
Strength=100
Cost=600
ConsideredAircraft=yes
[TANK]
Strength=300
Cost=700
[TANKD]
Strength=300
Cost=900
DontScore=yes
[HOVER]
Strength=300
Cost=1000
ConsideredAircraft=yes
[CARRIER]
Strength=300
Cost=2000
Spawns=PLANE
[PLANE]
Strength=200
Cost=1500
[BLDG]
Strength=500
Cost=1000
";

fn force_values_of(sim: &Simulation, house: InternedId) -> (i32, i32, i32) {
    let values = sim.houses[&house].tracking().force_values();
    (values.infantry, values.vehicles, values.air)
}

#[test]
fn force_values_follow_the_objects_on_the_map() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(VALUE_RULES),
        &IniFile::from_str("[BLDG]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(3);
    let [americans, russians] = ["Americans", "Russians"].map(|name| {
        let house = sim.interner.intern(name);
        let mut state = HouseState::new(house, 0, None, false, 0, 10);
        state.project_country_mults(&rules, &sim.interner);
        sim.houses.register(state);
        house
    });
    let ids: Vec<u64> = [
        "GI", "JUMP", "TANK", "TANKD", "HOVER", "CARRIER", "PLANE", "BLDG",
    ]
    .iter()
    .enumerate()
    .map(|(n, kind)| {
        sim.spawn_object_at_height(kind, "Americans", 10 + 4 * n as u16, 10, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} spawns"))
    })
    .collect();

    assert_eq!(force_values_of(&sim, americans), (200, 800, 3600));

    sim.change_owner(ids[2], russians);
    assert_eq!(force_values_of(&sim, americans), (200, 450, 3600));
    assert_eq!(force_values_of(&sim, russians), (0, 700, 0));

    for id in ids {
        sim.uninit_with_rules(id, &rules);
    }
    assert_eq!(force_values_of(&sim, americans), (0, 0, 0));
    assert_eq!(force_values_of(&sim, russians), (0, 0, 0));
}

#[test]
fn vehicle_and_infantry_totals_follow_tracking() {
    let (mut sim, rules, house) = one_house();
    let ids: Vec<u64> = ["TANK", "GI", "BLDG", "B1X1", "PLANE"]
        .iter()
        .enumerate()
        .map(|(n, kind)| {
            sim.spawn_object_at_height(kind, "Americans", 10 + 4 * n as u16, 10, 0, 0, &rules)
                .unwrap_or_else(|| panic!("{kind} spawns"))
        })
        .collect();
    let tracking = sim.houses[&house].tracking();
    assert_eq!(tracking.vehicles(), 2, "the tank and the 1x1 undeployer");
    assert_eq!(tracking.infantry(), 1);
    assert_eq!(tracking.buildings(), 1);

    for id in ids {
        sim.uninit_with_rules(id, &rules);
    }
    sim.flush_pending_delete();
    let tracking = sim.houses[&house].tracking();
    assert_eq!((tracking.vehicles(), tracking.infantry()), (0, 0));
}

#[test]
fn naval_tracking_uses_unit_naval_and_exact_zero_passengers() {

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[VehicleTypes]\n0=BOAT\n1=TRANSPORT\n2=NEGATIVE\n3=IGNORED\n4=UNSCORED\n\
             [BuildingTypes]\n0=DEPLOYED\n\
             [BOAT]\nStrength=100\nNaval=yes\n\
             [TRANSPORT]\nStrength=100\nNaval=yes\nPassengers=3\n\
             [NEGATIVE]\nStrength=100\nNaval=yes\nPassengers=-1\n\
             [IGNORED]\nStrength=100\nNaval=yes\nInsignificant=yes\n\
             [UNSCORED]\nStrength=100\nNaval=yes\nDontScore=yes\n\
             [DEPLOYED]\nStrength=100\nNaval=yes\nUndeploysInto=BOAT\n",
        ),
        &IniFile::from_str("[DEPLOYED]\nFoundation=1x1\n"),
    )
    .unwrap();
    assert_eq!(rules.object("NEGATIVE").unwrap().passengers, -1);
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let ids: Vec<_> = [
        "BOAT",
        "TRANSPORT",
        "NEGATIVE",
        "IGNORED",
        "UNSCORED",
        "DEPLOYED",
    ]
    .into_iter()
    .map(|kind| {
        sim.spawn_object_limbo_at_height(kind, "Americans", 10, 10, 0, 0, &rules)
            .unwrap()
    })
    .collect();
    let tracking = sim.houses[&owner].tracking();
    assert_eq!(
        (tracking.vehicles(), tracking.navy(), tracking.buildings()),
        (4, 1, 0)
    );
    for id in ids {
        sim.uninit_with_rules(id, &rules);
    }
    sim.flush_pending_delete();
    let tracking = sim.houses[&owner].tracking();
    assert_eq!(
        (tracking.vehicles(), tracking.navy(), tracking.buildings()),
        (0, 0, 0)
    );
}

#[test]
fn naval_tracking_retains_limbo_capture_and_reload_deletion_authority() {
    use crate::sim::snapshot::GameSnapshot;

    let (mut sim, rules, first) = one_house();
    let second = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(second, 1, None, false, 0, 10));
    let boat = sim
        .spawn_object_at_height("BOAT", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let transport = sim
        .spawn_object_limbo_at_height("TRANSPORT", "Americans", 14, 10, 0, 0, &rules)
        .unwrap();
    assert_eq!(
        (
            sim.houses[&first].tracking().vehicles(),
            sim.houses[&first].tracking().navy()
        ),
        (2, 1)
    );
    sim.techno_limbo_with_rules(boat, &rules);
    assert_eq!(sim.houses[&first].tracking().active_for_test().0, 0);
    assert_eq!(
        sim.houses[&first].tracking().navy(),
        1,
        "Limbo is not destruction"
    );
    sim.change_owner(boat, second);
    assert_eq!(
        (
            sim.houses[&first].tracking().navy(),
            sim.houses[&second].tracking().navy()
        ),
        (0, 1)
    );

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let expected_hash = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "tracked-navy", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), expected_hash);
    restored
        .houses
        .get_mut(&second)
        .unwrap()
        .tracking_mut_for_test()
        .set_naval_land_for_test(1, 0, 0);
    assert_ne!(
        restored.state_hash(),
        expected_hash,
        "the navy scalar participates in the world hash"
    );
    restored
        .houses
        .get_mut(&second)
        .unwrap()
        .tracking_mut_for_test()
        .set_naval_land_for_test(1, 1, 0);
    let facts = *restored
        .substrate
        .entities
        .get(boat)
        .unwrap()
        .tracking_facts();
    *restored
        .substrate
        .entities
        .get_mut(boat)
        .unwrap()
        .tracking_facts_mut_for_test() = Default::default();
    assert_ne!(
        restored.state_hash(),
        expected_hash,
        "future removal admission also participates in the hash"
    );
    *restored
        .substrate
        .entities
        .get_mut(boat)
        .unwrap()
        .tracking_facts_mut_for_test() = facts;
    assert_eq!(restored.state_hash(), expected_hash);

    for candidate in [&mut sim, &mut restored] {
        candidate.uninit_with_rules(boat, &rules);
        assert_eq!(
            candidate.houses[&second].tracking().navy(),
            1,
            "UnInit leaves tracking until the destructor drain"
        );
        candidate.flush_pending_delete();
        assert_eq!(candidate.houses[&second].tracking().navy(), 0);
        candidate.uninit_with_rules(transport, &rules);
        candidate.flush_pending_delete();
        assert_eq!(candidate.houses[&first].tracking().vehicles(), 0);
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}

#[test]
fn a_captured_human_construction_yard_cancels_placement() {
    use crate::sim::world::{FrameEffects, LifecycleOutput};
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=YARD\n1=PLANT\n[YARD]\nConstructionYard=yes\n[PLANT]\n",
        ),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[PLANT]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(3);
    let human = sim.interner.intern("Americans");
    let computer = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(human, 0, None, true, 0, 10));
    sim.houses
        .register(HouseState::new(computer, 1, None, false, 0, 10));
    sim.session.set_current_house_for_test(Some(human));
    let [yard, plant] = [("YARD", 10), ("PLANT", 14)].map(|(kind, rx)| {
        sim.spawn_object_at_height(kind, "Americans", rx, 10, 0, 0, &rules)
            .unwrap()
    });
    let capture = |sim: &mut Simulation, id, to| {
        sim.lifecycle_outputs.clear_for_test();
        sim.change_owner_with_rules(id, to, &rules, None, &mut FrameEffects::default());
        sim.lifecycle_outputs
            .as_slice()
            .iter()
            .copied()
            .filter(|output| matches!(output, LifecycleOutput::ConstructionYardCaptured { .. }))
            .collect::<Vec<_>>()
    };
    assert!(capture(&mut sim, plant, computer).is_empty());
    assert_eq!(
        capture(&mut sim, yard, computer),
        [LifecycleOutput::ConstructionYardCaptured { owner: human }]
    );
    assert!(
        capture(&mut sim, yard, human).is_empty(),
        "a computer's yard"
    );
}
