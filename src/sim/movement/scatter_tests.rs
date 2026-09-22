use super::*;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::{FacingClass, locomotor::LocomotorState};
use crate::sim::world::owner_is_human;

fn no_rules() -> RuleSet {
    RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap()
}

fn with_mission(actor: &GameEntity, mission: MissionType) -> GameEntity {
    let mut actor = actor.clone();
    actor
        .mission
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_known(mission),
            queued: MissionId::NONE,
            suspended: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
    actor
}

#[test]
fn forced_scatter_leaves_a_train_in_place() {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=LOCO\n[LOCO]\nIsTrain=yes\nStrength=200\nSpeed=6\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("LOCO", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let rng = sim.scenario_rng.state();
    sim.scatter(
        id,
        Some(DriveCoord::cell(9, 10, 0)),
        ScatterFlags::new(true, true),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.scenario_rng.state(), rng);
    assert_eq!(sim.entities().get(id).unwrap().navigation.nav_com(), None);
}

#[test]
fn unit_flags_override_mission_scatter_and_nav_com() {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[Guard]\nScatter=no\n",
    ))
    .unwrap();
    let mut actor = GameEntity::test_default(1, "MTNK", "Allies", 5, 5);
    actor.set_category_for_test(EntityCategory::Unit);
    actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let guard = with_mission(&actor, MissionType::Guard);
    let hunt = with_mission(&actor, MissionType::Hunt);
    assert!(!unit_scatter_admitted(
        &StringInterner::new(),
        &guard,
        ScatterFlags::new(false, false),
        &rules,
        100
    ));
    assert!(unit_scatter_admitted(
        &StringInterner::new(),
        &guard,
        ScatterFlags::new(true, false),
        &rules,
        100
    ));
    assert!(unit_scatter_admitted(
        &StringInterner::new(),
        &hunt,
        ScatterFlags::new(false, false),
        &rules,
        100
    ));
    let mut nav = hunt.clone();
    nav.navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(8, 8)));
    assert!(!unit_scatter_admitted(
        &StringInterner::new(),
        &nav,
        ScatterFlags::new(true, false),
        &rules,
        100
    ));
    assert!(unit_scatter_admitted(
        &StringInterner::new(),
        &nav,
        ScatterFlags::new(false, true),
        &rules,
        100
    ));
}

#[test]
fn unit_checks_active_locomotor_and_body_rotation_not_stashed_slot_or_turret() {
    let rules = no_rules();
    let flags = ScatterFlags::new(true, true);
    let mut actor = GameEntity::test_default(1, "CMIN", "Allies", 5, 5);
    actor.set_category_for_test(EntityCategory::Unit);
    let mut actor = with_mission(&actor, MissionType::Move);
    actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
    assert!(!unit_scatter_admitted(
        &StringInterner::new(),
        &actor,
        flags,
        &rules,
        100
    ));
    assert!(crate::sim::movement::locomotor_owner::begin_drive_for_teleporter(&mut actor, 100));
    actor.turret_rotation_latch.set_for_test(true);
    actor
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(8, 8)));
    assert!(
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(DriveCoord::cell(6, 5, 0)))
            ))
    );
    assert!(
        unit_scatter_admitted(&StringInterner::new(), &actor, flags, &rules, 100),
        "no moving or turret gate, and no-kidding passes the NavCom"
    );
}

#[test]
fn unit_receiver_does_not_read_its_own_motion() {
    let mut actor = GameEntity::test_default(1, "MTNK", "Allies", 5, 5);
    actor.set_category_for_test(EntityCategory::Unit);
    let mut actor = with_mission(&actor, MissionType::Move);
    actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let head = DriveCoord::cell(6, 5, 0);
    actor
        .foot_speed
        .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
    assert!(
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_destination_for_test(Some(head))
                    .with_head_to_for_test(Some(head))
            ))
    );
    assert_eq!(super::super::motion_query::is_moving(&actor), Some(true));
    assert!(unit_scatter_admitted(
        &StringInterner::new(),
        &actor,
        ScatterFlags::new(true, true),
        &no_rules(),
        100
    ));
}

#[test]
fn building_receiver_is_the_object_no_op() {
    let building = GameEntity::test_default_of_category(
        1,
        "GAREFN",
        "Allies",
        5,
        5,
        EntityCategory::Structure,
    );
    let before = serde_json::to_value(&building).unwrap();
    let mut sim = Simulation::new();
    sim.substrate.entities.insert(building);
    let rng = sim.scenario_rng.state();
    assert!(
        !sim.scatter(
            1,
            None,
            ScatterFlags::new(true, true),
            &no_rules(),
            None,
            &mut crate::sim::world::FrameEffects::default()
        )
        .unwrap()
    );
    assert_eq!(
        serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap(),
        before
    );
    assert_eq!(sim.scenario_rng.state(), rng);
}

fn stock_eligibility() -> ScatterEligibility {
    ScatterEligibility {
        player_scatter: false,
        iq_scatter: 2,
    }
}

#[test]
fn scatter_dispatch_gate_matches_the_native_disjunction() {
    let stock = stock_eligibility();
    let techno = |house_iq| {
        Some(ScatterTechno {
            has_scatter_ability: false,
            house_iq,
        })
    };

    assert!(!scatter_dispatch_allowed(stock, false, false, techno(0)));

    assert!(scatter_dispatch_allowed(stock, true, false, techno(0)));

    assert!(scatter_dispatch_allowed(stock, false, true, techno(0)));

    assert!(scatter_dispatch_allowed(stock, false, false, techno(5)));

    assert!(scatter_dispatch_allowed(stock, false, false, techno(2)));
    assert!(!scatter_dispatch_allowed(stock, false, false, techno(1)));
}

#[test]
fn unforced_walk_reads_house_iq_ability_elite_and_player_scatter() {
    use crate::rules::ini_parser::IniFile;
    let rules = |player_scatter: bool| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n[IQ]\nScatter=2\n[CombatDamage]\nPlayerScatter={player_scatter}\n\
             [InfantryTypes]\n0=E1\n[E1]\nVeteranAbilities=SCATTER\n"
        )))
        .unwrap()
    };
    let stock = rules(false);
    let mut entities = EntityStore::new();
    let mut man = GameEntity::test_default(2, "E1", "Soviet", 5, 5);
    man.set_category_for_test(EntityCategory::Infantry);
    let owner = man.owner();
    entities.insert(man);
    let mut houses = crate::sim::houses::Houses::default();
    houses.register(HouseState::new(owner, 0, None, true, 0, 10));
    let interner = crate::sim::intern::test_interner();
    let walk = |entities: &EntityStore,
                houses: &crate::sim::houses::Houses,
                rules: &RuleSet,
                cell: &[u64]| {
        let mut admitted = crate::sim::occupancy::LayerIds::from_ids(cell.iter().copied());
        retain_scatter_admitted(&mut admitted, false, rules, entities, houses, &interner);
        admitted
    };
    for (iq, rank, expected) in [(1, 0, false), (2, 0, true), (1, 100, true)] {
        houses.get_mut(&owner).unwrap().set_current_iq_for_test(iq);
        entities
            .get_mut(2)
            .unwrap()
            .veterancy
            .set_rank_for_test(rank);
        assert_eq!(
            walk(&entities, &houses, &stock, &[2]),
            if expected { vec![2] } else { vec![] },
            "IQ={iq} rank={rank}"
        );
    }
    houses.get_mut(&owner).unwrap().set_current_iq_for_test(0);
    entities.get_mut(2).unwrap().veterancy.set_rank_for_test(0);
    assert_eq!(walk(&entities, &houses, &rules(true), &[2]), vec![2]);
    let mut elite = GameEntity::test_default(3, "E1", "Soviet", 5, 5);
    elite.set_category_for_test(EntityCategory::Infantry);
    elite.veterancy.set_rank_for_test(200);
    entities.insert(elite);
    assert_eq!(walk(&entities, &houses, &stock, &[3, 2]), vec![3, 2]);
    assert!(walk(&entities, &houses, &stock, &[2]).is_empty());
}

#[test]
fn unit_null_arm_moves_hover_and_jumpjet_units() {
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=ROBO\n1=DISK\n\
         [ROBO]\nStrength=200\nSpeed=6\nSpeedType=Hover\nMovementZone=AmphibiousDestroyer\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\
         [DISK]\nStrength=200\nSpeed=6\nSpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nJumpjetHeight=500\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let hover = sim
        .spawn_object("ROBO", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let jumpjet = sim
        .spawn_object("DISK", "Americans", 20, 20, 0, &rules)
        .unwrap();
    for (id, kind) in [
        (hover, LocomotorKind::Hover),
        (jumpjet, LocomotorKind::Jumpjet),
    ] {
        let actor = sim.substrate.entities.get(id).unwrap();
        assert_eq!(actor.locomotor.as_ref().unwrap().active_kind(), kind);
        assert!(
            crate::sim::movement::motion_query::is_moving(&actor) != Some(true)
                && actor.navigation.nav_com().is_none()
        );
    }
    let rng = sim.scenario_rng.state();
    let flags = ScatterFlags::new(true, true);
    let cell = scatter_nearby_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        hover,
        &rules,
    )
    .unwrap();
    assert!(
        !sim.scatter(
            hover,
            None,
            flags,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        )
        .unwrap()
    );
    let unit = sim.substrate.entities.get(hover).unwrap();
    assert!(
        crate::sim::movement::motion_query::is_moving(&unit) == Some(true),
        "the Hover route"
    );
    assert_eq!(
        unit.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(cell.0, cell.1))
    );
    assert_eq!((unit.position.rx(), unit.position.ry()), (10, 10));
    let cell = scatter_nearby_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        jumpjet,
        &rules,
    )
    .unwrap();
    assert!(
        !sim.scatter(
            jumpjet,
            None,
            flags,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        )
        .unwrap()
    );
    let unit = sim.substrate.entities.get(jumpjet).unwrap();
    assert_eq!(
        unit.navigation.nav_com(),
        Some(NavTargetRef::cell(cell.0, cell.1)),
        "the Jumpjet's setter writes its NavCom"
    );
    assert!(crate::sim::movement::motion_query::is_moving(&unit) == Some(true));
    assert_eq!(sim.scenario_rng.state(), rng);
}

#[test]
fn an_idle_tank_behind_a_cliff_scatters_every_sixty_four_frames() {
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nSpeedType=Track\n\
         MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let idle_scatter = |sim: &mut Simulation, frame: u32| {
        sim.session.set_binary_frame_for_test(frame);
        foot_idle_scatter(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            tank,
        );
        sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .nav_com()
    };
    assert_eq!(idle_scatter(&mut sim, 127), None, "no cliff");

    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(11, 11)
        .unwrap()
        .level = 4;
    assert_eq!(idle_scatter(&mut sim, 126), None, "off the cadence");
    let held = Some(NavTargetRef::cell(20, 20));
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .navigation
        .set_nav_com_for_test(held);
    assert_eq!(idle_scatter(&mut sim, 127), held, "a NavCom refuses");
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .navigation
        .set_nav_com_for_test(None);
    let rng = sim.scenario_rng.state();
    sim.session.set_binary_frame_for_test(127);
    let cell = scatter_nearby_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        tank,
        &rules,
    )
    .unwrap();
    assert_eq!(
        idle_scatter(&mut sim, 127),
        Some(NavTargetRef::cell(cell.0, cell.1))
    );
    assert_eq!(sim.scenario_rng.state(), rng);
}
