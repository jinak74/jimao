use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::mission::timer::MissionDispatchTimer;
use crate::sim::world::ObjectAiCtx;

const RULES: &str = "\
[InfantryTypes]
0=ENGINEER
1=E1
2=E3
[VehicleTypes]
0=LTNK
[BuildingTypes]
0=GAPOWR
[Guard]
Rate=.030
[Capture]
Rate=.016
[ENGINEER]
Strength=75
Speed=4
Engineer=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E1]
Strength=125
Speed=4
Occupier=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E3]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[LTNK]
Strength=300
Speed=6
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[GAPOWR]
Strength=750
";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("capture rules")
}

fn arena(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = Simulation::with_seed(0x4D4B20);
    for (name, side, human) in [("Russians", 1, false), ("Americans", 0, true)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    let plant = spawn(&mut sim, rules, "GAPOWR", "Russians", 16, 10);
    (sim, plant)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn capturer(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, ry: u16) -> u64 {
    let id = spawn(sim, rules, kind, owner, 10, ry);
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Capture), now)
        .unwrap();
    id
}

fn head_for(sim: &mut Simulation, rules: &RuleSet, id: u64, building: u64) {
    sim.assign_destination_represented(
        id,
        Some(NavTargetRef::object(building)),
        rules,
        &mut FrameEffects::default(),
    )
    .unwrap();
}

fn heading(sim: &Simulation, id: u64) -> Option<u64> {
    match sim.substrate.entities.get(id)?.navigation.nav_com() {
        Some(NavTargetRef::Object { id }) => Some(id),
        _ => None,
    }
}

fn mission(sim: &Simulation, id: u64) -> (MissionId, MissionId) {
    let mission = &sim.substrate.entities.get(id).unwrap().mission;
    (mission.current(), mission.queued())
}

fn capture(sim: &mut Simulation, rules: &RuleSet, id: u64) -> i32 {
    mission_capture(sim, rules, None, id, &mut FrameEffects::default())
}

const CAPTURE: MissionId = MissionId::from_known(MissionType::Capture);
const GUARD: MissionId = MissionId::from_known(MissionType::Guard);

#[test]
fn a_capturing_infantryman_heads_for_its_building_target() {
    let rules = rules();
    let (mut sim, plant) = arena(&rules);
    let engineer = capturer(&mut sim, &rules, "ENGINEER", "Americans", 10);
    let occupier = capturer(&mut sim, &rules, "E1", "Americans", 12);
    let rifleman = capturer(&mut sim, &rules, "E3", "Americans", 14);
    let tank = capturer(&mut sim, &rules, "LTNK", "Americans", 16);
    let all = [engineer, occupier, rifleman, tank];
    for id in all {
        sim.assign_target_represented(
            id,
            Some(TargetKind::Entity(plant)),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    }

    for id in all {
        let _ = capture(&mut sim, &rules, id);
    }

    for id in [engineer, occupier] {
        assert_eq!(heading(&sim, id), Some(plant));
        assert_eq!(mission(&sim, id), (CAPTURE, MissionId::NONE));
    }

    assert_eq!(heading(&sim, rifleman), None);
    assert_eq!(mission(&sim, rifleman), (CAPTURE, MissionId::NONE));
    assert_eq!(heading(&sim, tank), None);
    assert_eq!(mission(&sim, tank), (CAPTURE, GUARD));
}

#[test]
fn a_capturer_left_on_a_building_scatters_off_it() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let _hut = spawn(&mut sim, &rules, "GAPOWR", "Russians", 10, 14);

    let on =
        sim.with_object_placement_scope(|sim| capturer(sim, &rules, "ENGINEER", "Americans", 14));
    let off = capturer(&mut sim, &rules, "ENGINEER", "Americans", 18);

    let _ = capture(&mut sim, &rules, on);
    let _ = capture(&mut sim, &rules, off);

    let nav_com = |id| sim.substrate.entities.get(id).unwrap().navigation.nav_com();
    assert!(matches!(nav_com(on), Some(NavTargetRef::Cell { .. })));
    assert_eq!(nav_com(off), None);
    assert_eq!(mission(&sim, off), (CAPTURE, GUARD));
}

#[test]
fn a_computer_capturer_without_a_target_hunts_unless_an_occupier() {
    let rules = rules();
    let (mut sim, plant) = arena(&rules);
    let engineer = capturer(&mut sim, &rules, "ENGINEER", "Russians", 10);
    let occupier = capturer(&mut sim, &rules, "E1", "Russians", 12);
    for id in [engineer, occupier] {
        head_for(&mut sim, &rules, id, plant);
    }

    let _ = capture(&mut sim, &rules, engineer);
    let _ = capture(&mut sim, &rules, occupier);

    assert_eq!(heading(&sim, engineer), None);
    assert_eq!(
        mission(&sim, engineer),
        (CAPTURE, MissionId::from_known(MissionType::Hunt))
    );
    assert_eq!(heading(&sim, occupier), Some(plant));
    assert_eq!(mission(&sim, occupier), (CAPTURE, MissionId::NONE));
}
