use super::{ParaDropKind, Payload, board_passengers, launch, retarget, send_planes};
use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::drop_payload::{OBSERVED, Observed, drop_payload};
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::fresh_oracle_seam::{self, FreshCallRecord};
use crate::sim::superweapon::chronosphere_tests::{
    charge_super, click, retail_rules_binding, step,
};
use crate::sim::superweapon::spy_plane_tests::{
    edge, events, expected_pick, flag, int, world,
};
use crate::sim::timer::CdTimer;
use crate::sim::world::edge_cell::Edge;
use crate::sim::world::{PlacementEvidence, RevealOutcome, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::lepton;
use serde_json::{Value, json};

const PARADROP: &str = "ParaDropSpecial";
const AMER_PARADROP: &str = "AmericanParaDropSpecial";

const TARGET: (u16, u16) = (40, 40);

const WATER_SET: i32 = 50;

const INFANTRY: [&str; 3] = ["E1", "E2", "INIT"];

const PAST_THE_VECTOR: i32 = 0x5EED;

const LOCATION: [i32; 3] = [40 * 256 + 128, 40 * 256 + 128, 1500];
const FLY: &str = "{4A582746-9839-11D1-B709-00A024DDAFD1}";

fn retail_lists() -> Value {
    json!({"amer": [[0], [8]], "ally": [[0], [6]], "sov": [[1], [9]], "yuri": [[2], [6]]})
}

fn list_keys(lists: &Value) -> String {
    let mut keys = String::new();
    for (side, prefix) in [
        ("amer", "Amer"),
        ("ally", "Ally"),
        ("sov", "Sov"),
        ("yuri", "Yuri"),
    ] {
        let entries = |at: usize| lists[side][at].as_array().unwrap().iter().map(int);
        let types: Vec<&str> = entries(0)
            .map(|index| INFANTRY[usize::try_from(index).unwrap()])
            .collect();
        let nums: Vec<String> = entries(1).map(|num| num.to_string()).collect();
        if !types.is_empty() {
            keys += &format!("{prefix}ParaDropInf={}\n", types.join(","));
        }
        if !nums.is_empty() {
            keys += &format!("{prefix}ParaDropNum={}\n", nums.join(","));
        }
    }
    keys
}

fn names_unallocated_type(lists: &Value) -> bool {
    ["amer", "ally", "sov", "yuri"].iter().any(|side| {
        lists[side][0]
            .as_array()
            .unwrap()
            .iter()
            .any(|index| int(index) < 0)
    })
}

fn rules_text(lists: &str, plane: bool, radius: i32) -> String {
    let aircraft = if plane { "0=PDPLANE\n" } else { "" };
    format!(
        "[General]\n{lists}FlightLevel=1500\nParadropRadius={radius}\n\
         [InfantryTypes]\n0=E1\n1=E2\n2=INIT\n[VehicleTypes]\n[AircraftTypes]\n{aircraft}\
         [BuildingTypes]\n[SuperWeaponTypes]\n0={PARADROP}\n1={AMER_PARADROP}\n\
         [{PARADROP}]\nType=ParaDrop\n[{AMER_PARADROP}]\nType=AmerParaDrop\n\
         [E1]\nStrength=125\n[E2]\nStrength=125\n[INIT]\nStrength=125\n\
         [PDPLANE]\nStrength=400\nSpeed=15\nROT=2\nAmmo=100\nLandable=no\nSelectable=no\n\
         Spawned=yes\nSight=0\nLocomotor={FLY}\n",
    )
}

fn rules(lists: &str, plane: bool, radius: i32) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&rules_text(lists, plane, radius))).unwrap()
}

fn retail_list_rules(radius: i32) -> RuleSet {
    rules(&list_keys(&retail_lists()), true, radius)
}

fn paradrop_world(rules: RuleSet) -> (RuleSet, Simulation, InternedId) {
    let (rules, mut sim, americans) = world(rules);
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .set_projectile_water_set_base(WATER_SET);
    (rules, sim, americans)
}

fn set_tile(sim: &mut Simulation, cell: (u16, u16), offset: i32) {
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(cell.0, cell.1)
        .unwrap()
        .final_tile_index = WATER_SET + offset;
}

fn planes(sim: &Simulation) -> Vec<u64> {
    let mut planes: Vec<u64> = sim
        .substrate
        .entities
        .values()
        .filter(|entity| {
            sim.interner.resolve(entity.type_ref()) == "PDPLANE" && !entity.death.is_dying()
        })
        .map(|entity| entity.stable_id())
        .collect();
    planes.sort_unstable();
    planes
}

fn cargo(sim: &Simulation, plane: u64) -> Vec<u64> {
    sim.substrate
        .entities
        .get(plane)
        .unwrap()
        .passenger_role()
        .cargo()
        .map_or_else(Vec::new, |cargo| cargo.passengers().to_vec())
}

fn plane_at(sim: &mut Simulation, rules: &RuleSet, at: (u16, u16), passengers: u32) -> u64 {
    let id = sim
        .with_object_placement_scope(|sim| {
            sim.construct_object_limbo_at_height(
                "PDPLANE",
                "Americans",
                0,
                0,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        })
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .mission_only
        .mark();
    sim.with_object_placement_scope(|sim| {
        sim.reveal_constructed_object_at_height(
            id,
            at.0,
            at.1,
            0,
            0,
            PlacementEvidence::MarkSucceeded,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    })
    .unwrap();
    board_passengers(
        sim,
        rules,
        id,
        "Americans",
        crate::rules::object_type::ObjectCategory::Infantry,
        "E1",
        passengers,
        &mut Default::default(),
    );
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(1500));
    id
}

fn fill_spots(sim: &mut Simulation, cell: (u16, u16)) {
    for spot in [2, 3, 4] {
        let id = sim.substrate.allocate_stable_id();
        let mut blocker = GameEntity::test_default(id, "E1", "Americans", cell.0, cell.1);
        blocker.set_owner_for_test(sim.interner.intern("Americans"));
        blocker.set_type_ref_for_test(sim.interner.intern("E1"));
        blocker.set_category_for_test(EntityCategory::Infantry);
        blocker.set_is_voxel_for_test(false);
        blocker.set_sub_cell(Some(spot));
        {
            let (sub_x, sub_y) = lepton::subcell_lepton_offset(Some(spot));
            blocker.position.set_sub_x_for_test(sub_x);
            blocker.position.set_sub_y_for_test(sub_y);
        }
        sim.substrate.entities.insert(blocker);
        assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
    }
}

const NO_DROP_PLAYFIELD: PlayfieldBounds =
    PlayfieldBounds::from_normalized_local_size(32, 2, 4, 8, 8);

fn coord(value: &Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

fn chute_sounds(sim: &Simulation) -> Vec<(u16, u16)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::ChuteSound { world } => {
                let (rx, ry, ..) = world.to_cell_sub_z();
                Some((rx, ry))
            }
            _ => None,
        })
        .collect()
}

fn observe(can_enter: u8, drop: impl FnOnce()) -> (Vec<Observed>, Vec<FreshCallRecord>) {
    fresh_oracle_seam::install(vec![can_enter], Vec::new());
    OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
    drop();
    let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();
    let (records, _) = fresh_oracle_seam::finish();
    (observed, records)
}



#[test]
fn a_water_click_sends_the_plane_to_land_beside_it() {
    let (rules, mut sim, americans) = paradrop_world(retail_list_rules(1024));
    set_tile(&mut sim, TARGET, 3);
    let cell = sim
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(TARGET.0, TARGET.1)
        .unwrap();

    cell.land_type = 2;
    cell.speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    cell.base_speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let sw_type = charge_super(&mut sim, americans, PARADROP);

    assert!(launch(
        &mut sim,
        &rules,
        americans,
        TARGET.0,
        TARGET.1,
        ParaDropKind::Generic,
        sw_type,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let [plane] = planes(&sim)[..] else {
        panic!("one plane");
    };
    let target = sim
        .substrate
        .entities
        .get(plane)
        .unwrap()
        .attack_target
        .target();
    let Some(TargetKind::Cell(x, y)) = target else {
        panic!("a cell target: {target:?}");
    };
    assert_ne!((x, y), TARGET);
    assert!(
        x.abs_diff(TARGET.0) <= 1 && y.abs_diff(TARGET.1) <= 1,
        "{x},{y}"
    );
}


const PLANE_TARGET: (u16, u16) = (36, 40);
const OUTSIDE_TARGET: (u16, u16) = (58, 34);

const NAV_CELL: (u16, u16) = (20, 40);

fn mission_plane(sim: &mut Simulation, rules: &RuleSet, row: &Value, target: (u16, u16)) -> u64 {
    let id = plane_at(sim, rules, target, u32::from(flag(row, "passengers")));
    if flag(row, "nav_com") {
        let nav = NavTargetRef::cell(NAV_CELL.0, NAV_CELL.1);
        sim.assign_aircraft_destination(
            id,
            Some(nav),
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    let distance = int(&row["distance"]);
    let goal = TargetKind::Cell(target.0, target.1);
    let centre = |cell: u16| i32::from(cell) * 256 + 128;
    let mut placed = false;
    'search: for dy in 0..64 {
        for dx in (distance - 4).max(0)..distance + 8 {
            let (x, y) = (centre(target.0) + dx, centre(target.1) + dy);
            let plane = sim.substrate.entities.get_mut(id).unwrap();
            plane.position.set_rx_for_test((x / 256) as u16);
            plane.position.set_ry_for_test((y / 256) as u16);
            plane
                .position
                .set_sub_x_for_test(SimFixed::from_num(x % 256));
            plane
                .position
                .set_sub_y_for_test(SimFixed::from_num(y % 256));
            let entities = &sim.substrate.entities;
            let plane = entities.get(id).unwrap();
            if crate::sim::combat::object_distance_to(
                plane.stable_id(),
                &goal,
                &sim.substrate.entities,
                &sim.terrain_objects,
                &sim.projectiles,
                sim.resolved_terrain.as_ref(),
            ) == Some(distance)
            {
                placed = true;
                break 'search;
            }
        }
    }
    assert!(placed, "no spot {distance} leptons out");
    let mission = if row["mission"] == "approach" {
        MissionType::ParadropApproach
    } else {
        MissionType::ParadropOverfly
    };
    let plane = sim.substrate.entities.get_mut(id).unwrap();
    plane
        .attack_target
        .set_for_test(flag(row, "target").then(|| TargetKind::Cell(target.0, target.1)));
    if !flag(row, "nav_com") {
        plane.navigation.set_nav_com_for_test(None);
    }
    let passes = i8::try_from(int(&row["passes"])).unwrap();
    plane.mission_leaf.set_paradrop_passes_for_test(passes);
    plane
        .mission_leaf
        .set_aircraft_action_latch(int(&row["latch"]) != 0);
    plane.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(mission),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    id
}




fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[])
}

fn fly_out(
    sim: &mut Simulation,
    rules: &RuleSet,
    plane: u64,
    passengers: &[u64],
) -> (usize, Vec<Option<(MissionId, MissionId)>>) {
    let mut chutes = 0;
    let mut missions = vec![None; passengers.len()];
    let busy = |sim: &Simulation| {
        passengers.iter().any(|&id| {
            sim.substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.lifecycle.in_limbo() || entity.is_falling_down())
        })
    };
    let mut frames = 0;
    while sim.substrate.entities.contains(plane) || busy(sim) {
        sim.sound_events.clear_for_test();
        step(sim, rules);
        frames += 1;
        chutes += chute_sounds(sim).len();
        for (n, &id) in passengers.iter().enumerate() {
            if let Some(entity) = sim.substrate.entities.get(id)
                && !entity.lifecycle.in_limbo()
                && missions[n].is_none()
            {
                missions[n] = Some((entity.mission.queued(), entity.mission.current()));
            }
        }
        assert!(frames < 4000, "the plane never left");
    }
    (chutes, missions)
}

fn assert_landed(
    sim: &Simulation,
    passengers: &[u64],
    missions: &[Option<(MissionId, MissionId)>],
    around: (u16, u16),
    mission: MissionType,
) {
    let mission = MissionId::from_known(mission);
    for (&id, missions) in passengers.iter().zip(missions) {
        let entity = sim.substrate.entities.get(id).expect("landed");
        assert!(!entity.lifecycle.in_limbo() && !entity.is_falling_down());
        let off = |at: u16, centre: u16| (i32::from(at) - i32::from(centre)).abs();
        assert!(
            off(entity.position.rx(), around.0) <= 5 && off(entity.position.ry(), around.1) <= 5,
            "{id} landed at ({}, {})",
            entity.position.rx(),
            entity.position.ry()
        );
        let (queued, current) = missions.expect("left the plane");
        assert!(
            queued == mission || current == mission,
            "{queued:?} {current:?}"
        );
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_paradrops_land_their_lists_around_the_target() {
    for (name, count) in [(PARADROP, 6), (AMER_PARADROP, 8)] {
        let Some(rules) = retail_rules() else {
            return;
        };
        let (rules, mut sim, americans) = paradrop_world(rules);
        let sw_type = charge_super(&mut sim, americans, name);

        click(&mut sim, &rules, americans, name, TARGET);

        assert!(!sim.super_weapons[&americans][&sw_type].is_ready);
        let [plane] = planes(&sim)[..] else {
            panic!("one plane");
        };
        let entity = sim.substrate.entities.get(plane).unwrap();
        assert_eq!(entity.owner(), americans);
        assert!(entity.is_mission_only());
        assert_eq!(
            entity.mission.current(),
            MissionId::from_known(MissionType::ParadropApproach)
        );
        assert_eq!(
            entity.attack_target.target(),
            Some(TargetKind::Cell(TARGET.0, TARGET.1))
        );
        assert_eq!(entity.position.rx() + entity.position.ry(), 36);
        let passengers = cargo(&sim, plane);
        assert_eq!(passengers.len(), count, "{name}");
        for &id in &passengers {
            let passenger = sim.substrate.entities.get(id).unwrap();
            assert_eq!(sim.interner.resolve(passenger.type_ref()), "E1");
        }

        let (chutes, missions) = fly_out(&mut sim, &rules, plane, &passengers);

        assert_eq!(chutes, count, "{name}");
        assert_landed(&sim, &passengers, &missions, TARGET, MissionType::Guard);
    }
}

#[test]
fn retail_computer_paradrops_conscripts_past_the_enemy_base() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = paradrop_world(rules);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_base_center_for_test(Some(TARGET));
    let sw_type = charge_super(&mut sim, russians, PARADROP);

    super::super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!sim.super_weapons[&russians][&sw_type].is_ready);
    let [plane] = planes(&sim)[..] else {
        panic!("one plane");
    };
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(entity.owner(), russians);
    let target = (TARGET.0 + 2, TARGET.1 + 2);
    assert_eq!(
        entity.attack_target.target(),
        Some(TargetKind::Cell(target.0, target.1))
    );
    let passengers = cargo(&sim, plane);
    assert_eq!(passengers.len(), 9);
    for &id in &passengers {
        let passenger = sim.substrate.entities.get(id).unwrap();
        assert_eq!(sim.interner.resolve(passenger.type_ref()), "E2");
        assert_eq!(passenger.owner(), russians);
    }

    let (chutes, missions) = fly_out(&mut sim, &rules, plane, &passengers);

    assert_eq!(chutes, 9);
    assert_landed(&sim, &passengers, &missions, target, MissionType::Hunt);
}

fn ares_launch(
    rules: &RuleSet,
    sim: &mut Simulation,
    owner: InternedId,
    sw_type: InternedId,
) -> bool {
    let name = sim.interner.resolve(sw_type).to_owned();
    super::ares_launch(
        sim,
        rules,
        owner,
        sw_type,
        rules.super_weapon(&name).unwrap(),
        TARGET,
        &mut crate::sim::world::FrameEffects::default(),
    )
}

fn cargo_types(sim: &Simulation) -> Vec<Vec<&str>> {
    planes(sim)
        .into_iter()
        .map(|plane| {
            cargo(sim, plane)
                .into_iter()
                .map(|id| {
                    sim.interner
                        .resolve(sim.substrate.entities.get(id).unwrap().type_ref())
                })
                .collect()
        })
        .collect()
}

#[test]
fn ares_super_paradrop_planes_carry_every_type() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let text = rules_text("AllyParaDropInf=E1\nAllyParaDropNum=6\n", true, 1024)
        .replacen("[VehicleTypes]\n", "[VehicleTypes]\n0=MTNK\n", 1)
        .replacen(
            "Type=ParaDrop\n",
            "Type=ParaDrop\nParaDrop.Count=3\nParaDrop.Types=E1,PDPLANE,MTNK\n\
             ParaDrop.Num=2,3\nParaDrop.Plane2.Types=INIT\n\
             ParaDrop.GDI.Plane3.Types=E2\nParaDrop.GDI.Plane3.Num=1\n",
            1,
        )
        + "[MTNK]\nStrength=300\n[Sides]\nGDI=x\nNod=x\n";
    let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(&text))
        .process()
        .expect("per-Super paradrop rules process");
    let rules = RuleSet::from_processed_rules(&processed).expect("per-Super paradrop projection");
    let (rules, mut sim, owner) = paradrop_world(rules);
    let sw_type = charge_super(&mut sim, owner, PARADROP);

    assert!(ares_launch(&rules, &mut sim, owner, sw_type));

    let full = ["MTNK", "MTNK", "MTNK", "E1", "E1"];
    assert_eq!(cargo_types(&sim), [&full[..], &full[..], &["E2"][..]]);
}

fn ares_fourth_side_rules(lists: &str, fourth: &str) -> RuleSet {
    let text = format!(
        "{}\n[Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n[Fourth]\n{fourth}\n",
        rules_text(lists, true, 1024)
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(&text))
        .process()
        .expect("fourth-side paradrop rules process");
    RuleSet::from_processed_rules(&processed).expect("fourth-side paradrop projection")
}

#[test]
fn ares_fourth_side_paradrop_uses_side_lists_and_none_plane_falls_back() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (rules, mut sim, owner) = paradrop_world(ares_fourth_side_rules(
        "AllyParaDropInf=E1\nAllyParaDropNum=6\n",
        "ParaDrop.Types=E2\nParaDrop.Num=2\nParaDrop.Aircraft=none\n",
    ));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_side_index_for_test(3);
    let sw_type = charge_super(&mut sim, owner, PARADROP);
    assert!(ares_launch(&rules, &mut sim, owner, sw_type));
    let [plane] = planes(&sim)[..] else {
        panic!("one plane");
    };
    let cargo = cargo(&sim, plane);
    assert_eq!(cargo.len(), 2);
    for id in cargo {
        assert_eq!(
            sim.interner
                .resolve(sim.substrate.entities.get(id).unwrap().type_ref()),
            "E2"
        );
    }
}

fn ares_country_paradrop_rules(country: &str) -> RuleSet {
    let text = format!(
        "{}
[Sides]
GDI=x
Nod=x
ThirdSide=x
Fourth=x
         [Fourth]
ParaDrop.Types=E2
ParaDrop.Num=2
ParaDrop.Aircraft=PDPLANE
         [Countries]
0=Greece
[Greece]
Side=Fourth
{}
",
        rules_text(
            "AllyParaDropInf=E1
AllyParaDropNum=6
",
            true,
            1024
        ),
        country
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(&text))
        .process()
        .expect("country paradrop rules process");
    RuleSet::from_processed_rules(&processed).expect("country paradrop projection")
}

fn ares_country_paradrop_world(country: &str) -> (RuleSet, Simulation, InternedId) {
    let (rules, mut sim, owner) = paradrop_world(ares_country_paradrop_rules(country));
    let country = sim.interner.intern("Greece");
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_side_index_for_test(3);
    house.set_country_for_test(Some(country));
    (rules, sim, owner)
}

#[test]
fn ares_country_paradrop_lists_beat_the_side_lists() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (rules, mut sim, owner) = ares_country_paradrop_world(
        "ParaDrop.Types=E1
ParaDrop.Num=5
",
    );
    let sw_type = charge_super(&mut sim, owner, PARADROP);
    assert!(ares_launch(&rules, &mut sim, owner, sw_type));
    let [plane] = planes(&sim)[..] else {
        panic!("the country list has one entry, so one plane");
    };
    let cargo = cargo(&sim, plane);
    assert_eq!(cargo.len(), 5, "the country count replaces the side's two");
    for id in cargo {
        assert_eq!(
            sim.interner
                .resolve(sim.substrate.entities.get(id).unwrap().type_ref()),
            "E1"
        );
    }
}

#[test]
fn ares_country_types_without_counts_send_nothing() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (rules, mut sim, owner) = ares_country_paradrop_world(
        "ParaDrop.Types=E1
",
    );
    let sw_type = charge_super(&mut sim, owner, PARADROP);
    assert!(
        ares_launch(&rules, &mut sim, owner, sw_type),
        "the launch is still consumed"
    );
    assert!(
        planes(&sim).is_empty(),
        "no side fallback after a false resolver"
    );
}

#[test]
fn a_huge_passenger_count_boards_only_the_bound() {
    let limit = super::PARADROP_PASSENGER_LIMIT;
    let (rules, mut sim, _) = paradrop_world(retail_list_rules(1024));
    let plane = plane_at(&mut sim, &rules, TARGET, limit + 1);
    assert_eq!(cargo(&sim, plane).len(), limit as usize);
}
