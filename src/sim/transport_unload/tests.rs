use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::command::Command;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::passenger::PassengerRole;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::passability::LandType;
use crate::sim::world::effective_shared_cell_dummy;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::{ConcealOutcome, SimSoundEvent, Simulation};
use crate::util::fixed_math::{SIM_ZERO, SimFixed};

const OWNER: &str = "Americans";
const MAP: u16 = 40;

fn rules() -> RuleSet {
    rules_with_patch("")
}

fn rules_with_patch(patch: &str) -> RuleSet {
    let mut ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=BFRT\n1=FV\n2=LCRF\n3=BGGY\n4=HIND\n\
         [AircraftTypes]\n0=SHAD\n\
         [BuildingTypes]\n[Countries]\n0=Americans\n\n\
         [General]\nFixtureOnly=1\n\n\
         [Unload]\nRate=.016\n[Move]\nRate=.016\n[Guard]\nRate=.03\n\n\
         [E1]\nStrength=125\nArmor=none\nSpeed=4\nSize=1\nIFVMode=1\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\n\
         [BFRT]\nStrength=600\nArmor=heavy\nSpeed=4\nROT=5\nPassengers=5\nSizeLimit=2\n\
         OpenTopped=yes\nLeaveTransportSound=ExitTransport\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\n\
         [FV]\nStrength=200\nArmor=light\nSpeed=4\nROT=5\nPassengers=3\nSizeLimit=1\nTurret=yes\n\
         TurretCount=4\nWeaponCount=17\nGunner=yes\nNormalTurretWeapon=0\nMachineGunTurretWeapon=1\nMachineGunTurretIndex=2\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\n\
         [BGGY]\nStrength=100\nArmor=light\nSpeed=6\nROT=5\nSize=1\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\n\
         [LCRF]\nStrength=300\nArmor=light\nSpeed=6\nROT=5\nPassengers=12\nSizeLimit=12\nSpeedType=Hover\n\
         MovementZone=Amphibious\nLocomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\n\
         [SHAD]\nStrength=200\nArmor=light\nSpeed=14\nROT=5\nPassengers=5\nLandable=yes\n\
         SizeLimit=2\nSpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\n\
         [HIND]\nStrength=200\nArmor=light\nSpeed=14\nROT=5\nPassengers=5\nSizeLimit=2\n\
         SpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    );
    ini.merge(&IniFile::from_str(patch));
    RuleSet::from_ini(&ini).expect("transport unload test rules parse")
}

fn clear_costs() -> SpeedCostProfile {
    SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),

        float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    }
}

fn clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: clear_costs(),
        base_speed_costs: clear_costs(),
        allows_tiberium: true,
        ..crate::map::resolved_terrain::test_loader_clear_cell(rx, ry)
    }
}

fn water_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    let mut cell = clear_cell(rx, ry);
    let water = LandType::Water.as_index();
    cell.land_type = water;
    cell.base_land_type = water;
    let costs = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    cell.speed_costs = costs;
    cell.base_speed_costs = costs;
    cell
}

fn flat_terrain(water: impl Fn(u16, u16) -> bool) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(MAP, MAP, |rx, ry| {
        if water(rx, ry) {
            water_cell(rx, ry)
        } else {
            clear_cell(rx, ry)
        }
    })
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    grid: PathGrid,
}

impl Fixture {
    fn new(water: impl Fn(u16, u16) -> bool) -> Self {
        let rules = rules();
        let mut sim = Simulation::new();
        let span = i32::from(MAP);
        sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 0,
            off_fc: -span,
            off_100: -span,
            off_104: span * 2,
            off_108: span * 2,
        }));
        sim.install_resolved_terrain_for_new_map(flat_terrain(water));
        let grid = PathGrid::test_all_passable(MAP, MAP);
        install_fixture_path_grid(&mut sim.path_grid, Some(&grid));

        sim.set_playfield_size_height_for_test(Some(i32::from(MAP)));
        let terrain = sim.resolved_terrain.as_ref().expect("fixture terrain");
        *sim.zone_grid = Some(
            crate::sim::pathfinding::zone_map::ZoneGrid::build_with_terrain(
                &grid,
                terrain,
                &[],
                MAP,
                MAP,
            )
            .into(),
        );
        Self { sim, rules, grid }
    }

    fn spawn(&mut self, type_id: &str, rx: u16, ry: u16, facing: u8) -> u64 {
        self.sim
            .spawn_object(type_id, OWNER, rx, ry, facing, &self.rules)
            .unwrap_or_else(|| panic!("spawn {type_id}"))
    }

    fn board(&mut self, transport: u64, count: usize) -> Vec<u64> {
        let (trx, try_, open_topped) = {
            let t = self
                .sim
                .substrate
                .entities
                .get(transport)
                .expect("transport");
            let open_topped = self
                .sim
                .interner
                .object_type(t.type_ref(), &self.rules)
                .is_some_and(|object| object.open_topped);
            (t.position.rx(), t.position.ry(), open_topped)
        };
        let mut ids = Vec::with_capacity(count);
        for i in 0..count {
            let cell = (trx + 2 + i as u16, try_ + 2);
            let water = self
                .sim
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .unwrap()
                .land_type
                == LandType::Water.as_index();
            let pax = if water {

                self.sim
                    .spawn_object_limbo_at_height("E1", OWNER, cell.0, cell.1, 0, 0, &self.rules)
                    .unwrap()
            } else {
                let pax = self.spawn("E1", cell.0, cell.1, 0);
                assert_eq!(
                    self.sim.techno_limbo_with_rules(pax, &self.rules),
                    ConcealOutcome::Concealed
                );
                pax
            };
            let cargo = self
                .sim
                .substrate
                .entities
                .get_mut(transport)
                .and_then(|t| t.passenger_role_mut_for_test().cargo_mut())
                .expect("transport cargo");
            assert!(cargo.can_accept(1.0), "cargo accepts passenger {i}");
            cargo.board_forced_chain(&[(pax, 1.0)]);
            self.sim
                .substrate
                .entities
                .get_mut(pax)
                .expect("passenger")
                .set_passenger_role_for_test(PassengerRole::boarded_for_test(
                    transport,
                    open_topped,
                ));
            ids.push(pax);
        }
        ids
    }

    fn apply(&mut self, cmd: Command) -> bool {
        self.sim.apply_command(OWNER, &cmd, Some(&self.rules))
    }

    fn tick(&mut self) {
        let _ = self
            .sim
            .advance_tick(&[], Some(&self.rules), Some(&self.grid), None, 66);
    }

    fn frame(&self) -> u32 {
        self.sim.session.binary_frame()
    }

    fn revealed(&self, id: u64) -> bool {
        self.sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|e| !e.lifecycle.in_limbo())
    }

    fn cargo_ids(&self, transport: u64) -> Vec<u64> {
        self.sim
            .substrate
            .entities
            .get(transport)
            .and_then(|t| t.passenger_role().cargo())
            .map(|c| c.passengers().to_vec())
            .unwrap_or_default()
    }

    fn mission(&self, id: u64) -> MissionId {
        self.sim
            .substrate
            .entities
            .get(id)
            .expect("entity")
            .mission
            .current()
    }

    fn mission_queued(&self, id: u64) -> MissionId {
        self.sim
            .substrate
            .entities
            .get(id)
            .expect("entity")
            .mission
            .queued()
    }

    fn facing(&self, id: u64) -> u8 {
        self.sim
            .substrate
            .entities
            .get(id)
            .expect("entity")
            .body_facing_byte(self.sim.session.binary_frame())
    }

    fn cell(&self, id: u64) -> (u16, u16) {
        let e = self.sim.substrate.entities.get(id).expect("entity");
        (e.position.rx(), e.position.ry())
    }

    fn run_until_revealed(&mut self, ids: &[u64], max_ticks: usize) -> Vec<(u64, u32)> {
        self.run_until_revealed_with_missions(ids, max_ticks)
            .into_iter()
            .map(|(id, frame, _)| (id, frame))
            .collect()
    }

    fn run_until_revealed_with_missions(
        &mut self,
        ids: &[u64],
        max_ticks: usize,
    ) -> Vec<(u64, u32, MissionId)> {
        let mut order = Vec::with_capacity(max_ticks);
        for _ in 0..max_ticks {
            self.tick();
            for &id in ids {
                if self.revealed(id) && !order.iter().any(|(seen, _, _)| *seen == id) {
                    let mission = self
                        .sim
                        .substrate
                        .entities
                        .get(id)
                        .expect("passenger")
                        .mission
                        .effective();
                    order.push((id, self.frame(), mission));
                }
            }
            if order.len() == ids.len() {
                break;
            }
        }
        order
    }
}

#[test]
fn driven_vehicle_boards_at_arrival_and_unloads_at_the_moved_transport() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = rules_with_patch("[LCRF]\nSizeLimit=6\n");
    check_vehicle_transport_trip(fx, "LCRF", "BGGY");
}

#[test]
fn retail_soviet_transport_unloads_driven_tank_at_the_new_shore() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = retail.rules;
    check_vehicle_transport_trip(fx, "SAPC", "HTNK");
}

fn check_vehicle_transport_trip(mut fx: Fixture, carrier_type: &str, passenger_type: &str) {
    let transport = fx.spawn(carrier_type, 16, 16, 0);

    let passengers = [
        fx.spawn(passenger_type, 12, 16, 0),
        fx.spawn(passenger_type, 12, 18, 0),
    ];
    for passenger in passengers {
        assert!(fx.apply(Command::clicked_mission(
            passenger,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(transport)
        )));
    }
    for _ in 0..600 {
        fx.tick();
        if passengers.iter().all(|&id| !fx.revealed(id)) {
            break;
        }
    }
    let cargo = fx.cargo_ids(transport);
    assert_eq!(
        cargo.len(),
        passengers.len(),
        "both queued vehicles boarded"
    );
    for passenger in passengers {
        assert!(cargo.contains(&passenger));
        let passenger_entity = fx.sim.substrate.entities.get(passenger).unwrap();
        assert_eq!(
            passenger_entity
                .locomotor
                .as_ref()
                .unwrap()
                .track_valid(crate::sim::movement::track_process::TrackFamily::Drive,),
            Some(false),
            "boarding must follow track completion, not physical cell crossing"
        );
    }

    assert!(fx.apply(Command::Move {
        entity_id: transport,
        target_rx: 26,
        target_ry: 26,
    }));
    for _ in 0..600 {
        fx.tick();
        if fx.cell(transport) == (26, 26)
            && !crate::sim::movement::motion_query::is_moving(
                fx.sim.substrate.entities.get(transport).unwrap(),
            )
            .expect("transport locomotor motion query")
        {
            break;
        }
    }
    assert_eq!(fx.cell(transport), (26, 26), "transport moved with cargo");
    assert!(fx.apply(Command::UnloadPassengers {
        transport_id: transport
    }));
    assert_eq!(
        fx.run_until_revealed(&passengers, 300).len(),
        passengers.len()
    );
    for _ in 0..120 {
        fx.tick();
    }
    for passenger in passengers {
        let unloaded = fx.cell(passenger);
        assert!(
            unloaded.0.abs_diff(26) <= 3 && unloaded.1.abs_diff(26) <= 3,
            "passenger must remain by the exit, not return to the boarding cell: {unloaded:?}"
        );
    }
    assert!(fx.cargo_ids(transport).is_empty());
}

#[test]
fn bfrt_unloads_one_per_dispatch_in_reverse_boarding_order_while_turning() {
    let mut fx = Fixture::new(|_, _| false);
    let bfrt = fx.spawn("BFRT", 20, 20, 0);
    let pax = fx.board(bfrt, 5);
    assert_eq!(
        fx.cargo_ids(bfrt),
        pax.iter().rev().copied().collect::<Vec<_>>()
    );

    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed_with_missions(&pax, 200);
    let ids: Vec<u64> = order.iter().map(|(id, _, _)| *id).collect();
    assert_eq!(
        ids,
        pax.iter().rev().copied().collect::<Vec<_>>(),
        "cargo head (last boarded) leaves first"
    );

    assert_eq!(
        fx.facing(bfrt),
        0x20,
        "hull turned to put its rear to the exit"
    );
    for pair in order.windows(2) {
        let gap = pair[1].1 - pair[0].1;
        assert!(
            (14..=16).contains(&gap),
            "one passenger per [Unload] Rate dispatch: gap {gap} frames"
        );
    }

    assert!(order[0].1 < 8, "first ejection at frame {}", order[0].1);

    for (id, _, mission) in &order {
        assert_eq!(
            *mission,
            MissionId::from_known(MissionType::Move),
            "passenger {id} left on Move"
        );
    }
    let leave_sounds = fx
        .sim
        .sound_events
        .iter()
        .filter(|e| {

            matches!(e, SimSoundEvent::VocAtCoord { sound_id, coordinate, flags: 0 }
                if sound_id.name_in(&fx.rules) == "ExitTransport"
                    && coordinate.x >> 8 == 20 && coordinate.y >> 8 == 20)
        })
        .count();
    assert!(leave_sounds >= 1, "LeaveTransportSound at the transport");

    for _ in 0..40 {
        fx.tick();
    }
    assert_eq!(fx.mission(bfrt), MissionId::from_known(MissionType::Guard));
    assert!(fx.cargo_ids(bfrt).is_empty());
}

#[test]
fn internal_ejection_preserves_passenger_archive() {
    use crate::sim::combat::TargetKind;

    for transport_type in ["BFRT", "SHAD"] {
        let mut fx = Fixture::new(|_, _| false);
        let transport = fx.spawn(transport_type, 20, 20, 0);
        let passenger = fx.board(transport, 1)[0];
        let retained = Some(TargetKind::Cell(9, 9));
        fx.sim
            .substrate
            .entities
            .get_mut(passenger)
            .unwrap()
            .set_archive_target(retained);
        assert!(fx.apply(Command::UnloadPassengers {
            transport_id: transport,
        }));
        for _ in 0..120 {
            fx.tick();
            if fx.revealed(passenger) {
                break;
            }
        }
        assert!(fx.revealed(passenger), "{transport_type}: passenger leaves");
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .get(passenger)
                .unwrap()
                .archive_target(),
            retained,
            "{transport_type}: internal queue preserves passenger Archive"
        );
    }
}

#[test]
fn ejection_keeps_the_passengers_target_unless_it_leaves_another_houses_open_transport() {
    use crate::sim::combat::TargetKind;

    for (transport_type, other_house, keeps) in [
        ("BFRT", false, true),
        ("BFRT", true, false),
        ("LCRF", true, true),
        ("SHAD", false, true),
    ] {
        let mut fx = Fixture::new(|_, _| false);
        let transport = fx.spawn(transport_type, 20, 20, 0);
        let passenger = fx.board(transport, 1)[0];
        let target = Some(TargetKind::Cell(9, 9));
        let other = fx.sim.intern("Russians");
        let pax = fx.sim.substrate.entities.get_mut(passenger).unwrap();
        pax.attack_target.set_for_test(target);
        pax.passive_scan
            .set_passively_acquired_target_for_test(true);
        pax.seldom.weapon_burst.complete_shot(3);
        if other_house {
            fx.sim.substrate.entities.change_owner(passenger, other);
        }
        let mut effects = crate::sim::world::FrameEffects::default();
        if transport_type == "SHAD" {
            assert!(
                super::eject_from_aircraft(&mut fx.sim, &fx.rules, None, transport, &mut effects)
                    .is_some()
            );
        } else {
            assert!(matches!(
                super::eject_head_passenger(&mut fx.sim, &fx.rules, transport, &mut effects),
                super::EjectOutcome::Placed
            ));
        }
        assert!(fx.revealed(passenger), "{transport_type}: passenger leaves");
        let pax = fx.sim.substrate.entities.get(passenger).unwrap();
        let case = format!("{transport_type}, other house {other_house}");
        if keeps {
            assert_eq!(pax.attack_target.target(), target, "{case}");
            assert!(pax.passive_scan.acquired(), "{case}");
            assert_eq!(pax.seldom.weapon_burst.index(), 1, "{case}");
        } else {

            assert_eq!(pax.attack_target.target(), None, "{case}");
            assert!(!pax.passive_scan.acquired(), "{case}");
            assert_eq!(
                pax.seldom.weapon_burst.index(),
                i32::from(fx.rules.ares_form()),
                "{case}"
            );
        }
    }
}

#[test]
fn a_turreted_transport_that_is_no_gunner_unloads_everyone() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = rules_with_patch("[FV]\nGunner=no\n");
    let fv = fx.spawn("FV", 20, 20, 0);
    let pax = fx.board(fv, 3);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: fv }));
    for _ in 0..160 {
        fx.tick();
    }
    assert!(fx.cargo_ids(fv).is_empty());
    assert!(pax.iter().all(|&id| fx.revealed(id)));
}

#[test]
fn turreted_transport_keeps_its_last_passenger() {
    let mut fx = Fixture::new(|_, _| false);
    let fv = fx.spawn("FV", 20, 20, 0);
    let pax = fx.board(fv, 3);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: fv }));
    for _ in 0..120 {
        fx.tick();
    }
    assert_eq!(fx.cargo_ids(fv), vec![pax[0]], "first boarded stays aboard");
    assert!(fx.revealed(pax[1]) && fx.revealed(pax[2]));
    assert_eq!(fx.mission(fv), MissionId::from_known(MissionType::Guard));

    let mut fx = Fixture::new(|_, _| false);
    let fv = fx.spawn("FV", 20, 20, 0);
    let pax = fx.board(fv, 1);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: fv }));
    for _ in 0..80 {
        fx.tick();
    }
    assert!(fx.revealed(pax[0]));
    assert!(fx.cargo_ids(fv).is_empty());
}

#[test]
fn hover_transport_on_water_moves_to_shore_before_unloading() {
    let mut fx = Fixture::new(|rx, _| rx < 25);
    let lcrf = fx.spawn("LCRF", 20, 20, 0x40);
    let pax = fx.board(lcrf, 2);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: lcrf }));

    for _ in 0..3 {
        fx.tick();
    }
    let moving = fx.sim.substrate.entities.get(lcrf).is_some_and(|e| {
        crate::sim::movement::motion_query::is_moving(&e) == Some(true)
            || e.navigation.nav_com().is_some()
    });
    assert!(moving, "the landing craft is driven toward land first");
    assert_eq!(
        fx.cargo_ids(lcrf).len(),
        2,
        "nobody is dropped into the water"
    );

    let order = fx.run_until_revealed(&pax, 600);
    assert_eq!(order.len(), 2, "both passengers landed: {order:?}");
    let (trx, _) = fx.cell(lcrf);
    assert!(
        trx >= 25,
        "transport reached land before unloading (x={trx})"
    );
    for &id in &pax {
        let (rx, _) = fx.cell(id);
        assert!(rx >= 25, "passenger {id} placed on land (x={rx})");
    }
}

#[test]
fn hover_transport_on_water_is_sent_to_a_raised_bank() {
    let mut fx = Fixture::new(|rx, _| rx < 25);
    let terrain = fx.sim.resolved_terrain.as_mut().unwrap();
    for y in 0..MAP {
        for x in 25..MAP {
            terrain.cell_mut_for_test(x, y).unwrap().level = 2;
        }
    }
    let lcrf = fx.spawn("LCRF", 20, 20, 0x40);
    fx.board(lcrf, 2);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: lcrf }));

    let mut sent = None;
    for _ in 0..10 {
        fx.tick();
        sent = fx
            .sim
            .substrate
            .entities
            .get(lcrf)
            .unwrap()
            .navigation
            .nav_com();
        if sent.is_some() {
            break;
        }
    }
    assert!(
        matches!(sent, Some(crate::sim::components::NavTargetRef::Cell { rx, .. }) if rx >= 25),
        "sent to the raised bank: {sent:?}"
    );
}

#[test]
fn retail_hover_transport_fallback_assignment_survives_save_and_continues() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::world::FrameEffects;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    for kind in ["LCRF", "SAPC", "YHVR"] {
        let mut fx = Fixture::new(|_, _| true);
        fx.rules = retail.rules.clone();
        let carrier = fx.spawn(kind, 20, 20, 0);
        let passengers = fx.board(carrier, 2);
        let allocated: Vec<_> = (0..MAP)
            .flat_map(|y| (0..MAP).map(move |x| (x, y)))
            .filter(|&cell| cell != (0, 0))
            .collect();
        fx.sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .test_set_native_allocated_cells(&allocated);
        assert!(fx.apply(Command::UnloadPassengers {
            transport_id: carrier
        }));

        for _ in 0..120 {
            let result = fx
                .sim
                .advance_tick(&[], Some(&fx.rules), Some(&fx.grid), None, 66);
            assert!(result.frame_committed, "{kind}: {result:?}");
            if fx
                .sim
                .substrate
                .entities
                .get(carrier)
                .unwrap()
                .mission
                .current()
                == MissionId::from_known(MissionType::Unload)
            {
                break;
            }
        }
        let entity = fx.sim.substrate.entities.get(carrier).unwrap();
        assert_eq!(
            entity.mission.current(),
            MissionId::from_known(MissionType::Unload)
        );
        assert_eq!(entity.navigation.nav_com(), None, "{kind}: completed frame");
        assert_eq!(entity.mission.handler_state(), super::STATE_PICK_EXIT);
        assert!(passengers.iter().all(|&id| !fx.revealed(id)));

        assert_eq!(
            super::unit_mission_unload(
                &mut fx.sim,
                &fx.rules,
                carrier,
                &mut FrameEffects::default(),
            ),
            10
        );
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .get(carrier)
                .unwrap()
                .navigation
                .nav_com(),
            Some(NavTargetRef::cell(0, 0)),
            "{kind}: handler handoff"
        );
        let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&fx.sim, 17, 23, "shore", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
            .unwrap()
            .sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.resolved_terrain,
            &mut restored.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&fx.sim),
        );
        *restored.resolved_terrain = (*fx.sim.resolved_terrain).clone();
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(
            fx.sim.resolved_terrain.as_ref().unwrap().clone(),
            fx.sim.terrain_speed_config().clone(),
            &fx.rules,
        );
        assert!(restored.rebuild_dynamic_navigation(&fx.rules));

        let control_dummy = effective_shared_cell_dummy(
            fx.sim.resolved_terrain.as_ref(),
            &fx.sim.shared_cell_dummy,
        );
        restored.bind_shared_cell_dummy(control_dummy.fork_query_identity());
        assert!(
            !effective_shared_cell_dummy(
                restored.resolved_terrain.as_ref(),
                &restored.shared_cell_dummy
            )
            .same_identity(&control_dummy)
        );
        *fx.sim.scenario_rng = crate::sim::rng::SimRng::new(0);

        fx.sim.reset_planning_after_player_load();
        for id in fx.sim.substrate.entities.keys_sorted() {
            fx.sim.substrate.restore_move_sound_state_after_load(id);
        }
        assert_eq!(
            restored.state_hash(),
            fx.sim.state_hash(),
            "{kind}: restored assignment"
        );
        for sim in [&mut fx.sim, &mut restored] {
            sim.resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity((40, 41));
            assert_eq!(
                crate::sim::movement::nav_target_coordinate(
                    NavTargetRef::cell(0, 0),
                    Some(carrier),
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.terrain_objects,
                    sim.resolved_terrain.as_ref(),
                    Some((&fx.rules, &sim.interner))
                )
                .unwrap()
                .x,
                40 * 256 + 128
            );

            assert_eq!(
                super::unit_mission_unload(sim, &fx.rules, carrier, &mut FrameEffects::default()),
                10
            );
        }
        for _ in 0..8 {
            for sim in [&mut fx.sim, &mut restored] {
                let result = sim.advance_tick(&[], Some(&fx.rules), Some(&fx.grid), None, 66);
                assert!(result.frame_committed, "{kind}: {result:?}");
            }
            assert_eq!(
                restored.state_hash(),
                fx.sim.state_hash(),
                "{kind}: continued fallback"
            );
        }
        assert!(passengers.iter().all(|&id| !fx.revealed(id)));
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .get(carrier)
                .unwrap()
                .navigation
                .nav_com(),
            None,
            "{kind}: Hover rejected cell(0,0) on continuation"
        );
    }
}

#[test]
fn move_order_cancels_a_running_unload() {
    let mut fx = Fixture::new(|_, _| false);
    let bfrt = fx.spawn("BFRT", 20, 20, 0);
    let pax = fx.board(bfrt, 5);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));
    let mut out = 0usize;
    for _ in 0..60 {
        fx.tick();
        out = pax.iter().filter(|&&id| fx.revealed(id)).count();
        if out >= 2 {
            break;
        }
    }
    assert!((2..5).contains(&out), "unload in progress ({out} out)");

    assert!(fx.apply(Command::Move {
        entity_id: bfrt,
        target_rx: 30,
        target_ry: 30,
    }));
    for _ in 0..80 {
        fx.tick();
    }
    let now_out = pax.iter().filter(|&&id| fx.revealed(id)).count();
    assert_eq!(
        now_out, out,
        "no further passenger leaves after the Move order"
    );
    assert_eq!(fx.cargo_ids(bfrt).len(), 5 - out);
    assert_ne!(fx.mission(bfrt), MissionId::from_known(MissionType::Unload));
}

#[test]
fn nighthawk_unloads_only_when_landed() {
    let mut fx = Fixture::new(|_, _| false);
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let pax = fx.board(shad, 2);
    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.resolved_terrain,
        shad,
        600,
    );
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));
    assert_eq!(fx.mission(shad), MissionId::from_known(MissionType::Unload));
    for _ in 0..30 {
        Simulation::set_object_height_unmarked(
            &mut fx.sim.substrate,
            &fx.sim.resolved_terrain,
            shad,
            600,
        );
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
    }
    assert_eq!(fx.cargo_ids(shad).len(), 2, "airborne: nothing leaves");

    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.resolved_terrain,
        shad,
        0,
    );
    let pitch = |fx: &mut Fixture, angle: SimFixed| {
        fx.sim
            .substrate
            .entities
            .get_mut(shad)
            .expect("aircraft")
            .flight_attitude
            .approach(0, 1, angle);
    };
    pitch(&mut fx, SimFixed::from_num(1));
    for _ in 0..30 {
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
    }
    assert_eq!(fx.cargo_ids(shad).len(), 2, "pitched: nothing leaves");

    pitch(&mut fx, SIM_ZERO);
    let dispatch = |fx: &mut Fixture, frames: u32| {
        for _ in 0..frames {
            crate::sim::aircraft::dispatch_mission(
                &mut fx.sim,
                shad,
                &fx.rules,
                &mut Default::default(),
            );
            let session = &mut *fx.sim.session;
            session.set_binary_frame_for_test(session.binary_frame() + 1);
        }
    };
    dispatch(&mut fx, 80);
    assert!(fx.revealed(pax[1]), "landed: the cargo head leaves");

    let tether = |fx: &Fixture| {
        fx.sim
            .substrate
            .entities
            .get(shad)
            .unwrap()
            .seldom
            .tether
            .partner()
    };
    assert_eq!(tether(&fx), Some(pax[1]));
    assert!(!fx.revealed(pax[0]), "the next waits for the tether");

    crate::sim::radio::transmit_to_contact(
        &mut fx.sim,
        pax[1],
        crate::sim::radio::RadioMessage::RequestClearance,
        &fx.rules,
        &mut Default::default(),
    );
    assert_eq!(tether(&fx), None);
    dispatch(&mut fx, 16);
    assert!(
        fx.revealed(pax[0]),
        "released: the next leaves on its dispatch"
    );
    for &id in &pax {
        assert_eq!(fx.cell(id), (20, 20), "placed at the aircraft's cell");
    }
    assert!(fx.cargo_ids(shad).is_empty());
}

#[test]
fn nighthawk_ejects_five_passengers_to_scanned_neighbours() {
    let mut fx = Fixture::new(|_, _| false);
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let pax = fx.board(shad, 5);
    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.resolved_terrain,
        shad,
        0,
    );
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));

    type Surfaced = (u64, u32, MissionId, Option<(u16, u16)>);
    let mut out: Vec<Surfaced> = Vec::new();
    for _ in 0..1200 {
        fx.tick();
        for &id in &pax {
            if fx.revealed(id) && !out.iter().any(|(seen, ..)| *seen == id) {

                if let Some(&(previous, ..)) = out.last() {
                    assert_ne!(
                        fx.cell(previous),
                        (20, 20),
                        "{id} left before {previous} stepped away"
                    );
                }
                let e = fx.sim.substrate.entities.get(id).expect("passenger");
                let dest =
                    crate::sim::movement::movement_goal_cell(e).or(match e.navigation.nav_com() {
                        Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => {
                            Some((rx, ry))
                        }
                        _ => None,
                    });
                out.push((id, fx.frame(), e.mission.effective(), dest));
            }
        }
        if out.len() == pax.len() {
            break;
        }
    }
    assert_eq!(out.len(), 5, "all five passengers ejected: {out:?}");
    assert_eq!(
        out.iter().map(|(id, ..)| *id).collect::<Vec<_>>(),
        pax.iter().rev().copied().collect::<Vec<_>>(),
        "cargo head first"
    );
    for pair in out.windows(2) {
        let gap = pair[1].1 - pair[0].1;
        assert!(
            gap >= 14,
            "one per [Unload] dispatch at most: gap {gap} ({out:?})"
        );
    }
    let neighbours: Vec<(u16, u16)> = super::DIRECTION_DELTAS
        .iter()
        .map(|(dx, dy)| ((20 + dx) as u16, (20 + dy) as u16))
        .collect();
    for (id, _, mission, dest) in &out {
        assert_eq!(
            *mission,
            MissionId::from_known(MissionType::Move),
            "passenger {id} left on Queue_Mission(Move)"
        );
        let dest = dest.unwrap_or_else(|| panic!("passenger {id} has a Move destination"));
        assert!(
            neighbours.contains(&dest),
            "passenger {id} sent to a neighbour of the aircraft cell, got {dest:?}"
        );
    }

    assert_eq!(out[0].3, Some((20, 21)), "first passenger scanned S first");

    for _ in 0..400 {
        fx.tick();
    }
    assert!(fx.cargo_ids(shad).is_empty());
    assert_eq!(fx.mission(shad), MissionId::from_known(MissionType::Guard));
}

#[test]
fn rifleman_boards_a_landed_nighthawk() {
    let mut fx = Fixture::new(|_, _| false);
    let shad = fx.spawn("SHAD", 20, 20, 0);
    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.resolved_terrain,
        shad,
        0,
    );
    let soldier = fx.spawn("E1", 23, 20, 0);
    assert!(fx.apply(Command::MegaMission {
        entity_id: soldier,
        mission: MissionType::Enter,
        target: None,
        destination: Some(crate::sim::combat::TargetKind::Entity(shad)),
    }));
    for _ in 0..400 {
        if fx.cargo_ids(shad) == [soldier] {
            break;
        }
        fx.tick();
    }
    assert_eq!(fx.cargo_ids(shad), [soldier], "he boards the aircraft");
    assert!(!fx.revealed(soldier));
}

#[test]
fn aircraft_unload_keeps_the_transporter_until_the_aircraft_goes() {
    use crate::sim::passenger::{BoardingArm, board_passenger};
    use crate::sim::world::{FrameEffects, UninitContext};
    let mut fx = Fixture::new(|_, _| false);
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let soldier = fx.spawn("E1", 22, 22, 0);
    assert!(board_passenger(
        &mut fx.sim,
        &fx.rules,
        soldier,
        shad,
        BoardingArm::InfantryTransport,
        None,
        &mut FrameEffects::default(),
    ));
    let transporter = |fx: &Fixture| {
        let soldier = fx.sim.substrate.entities.get(soldier).unwrap();
        soldier.passenger_role().transporter()
    };
    assert_eq!(transporter(&fx), Some(shad), "boarding sets it");
    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.resolved_terrain,
        shad,
        0,
    );
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));
    for _ in 0..60 {
        if fx.revealed(soldier) {
            break;
        }
        fx.tick();
    }
    assert!(fx.revealed(soldier), "the soldier left the aircraft");
    if fx.rules.ares_form() {
        assert_eq!(transporter(&fx), None, "Ares clears it on the way out");
        return;
    }
    assert_eq!(transporter(&fx), Some(shad), "the aircraft unload keeps it");

    fx.sim
        .uninit_with_context(shad, UninitContext::new(&fx.rules));
    assert_eq!(transporter(&fx), Some(shad), "a live hull's Limbo keeps it");
    fx.tick();
    assert_eq!(transporter(&fx), None, "the aircraft's removal clears it");
}

#[test]
fn ifv_keeps_gunner_weapon_when_every_exit_is_refused() {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;

    let mut fx = Fixture::new(|_, _| false);
    {
        let terrain = fx.sim.resolved_terrain.as_mut().expect("terrain");
        for (dx, dy) in super::DIRECTION_DELTAS {
            let cell = terrain
                .cell_mut_for_test((20 + dx) as u16, (20 + dy) as u16)
                .expect("neighbour cell");
            cell.bridge_facts.raw_flags |= BRIDGE_FLAG_STRUCTURAL;
        }
    }
    let fv = fx.spawn("FV", 20, 20, 0);
    let pax = fx.board(fv, 1);
    fx.sim
        .substrate
        .entities
        .get_mut(fv)
        .expect("ifv")
        .set_gunner_weapon(1, fx.rules.object("FV").unwrap(), fx.rules.ares());
    assert!(fx.apply(Command::UnloadPassengers { transport_id: fv }));

    let mut reached_eject = false;
    for _ in 0..120 {
        fx.tick();
        let e = fx.sim.substrate.entities.get(fv).expect("ifv");
        if e.mission.current() == MissionId::from_known(MissionType::Unload)
            && e.mission.handler_state() == super::STATE_EJECT
        {
            reached_eject = true;
        }
        assert_eq!(
            (e.current_weapon_number(), e.current_turret_index()),
            (1, 2),
            "gunner weapon and turret retained across a refused ejection"
        );
    }
    assert!(reached_eject, "the handler reached state 3");
    assert!(!fx.revealed(pax[0]), "nobody left");
    assert_eq!(fx.cargo_ids(fv), vec![pax[0]]);
}

#[test]
fn relaxed_pass_drives_vehicle_passenger_to_the_fnpc_cell() {
    let ring_two = |x: u16, y: u16| (i32::from(x) - 20).abs().max((i32::from(y) - 20).abs()) == 2;
    let mut fx = Fixture::new(ring_two);
    let bfrt = fx.spawn("BFRT", 20, 20, 0x20);
    let bggy = fx.spawn("BGGY", 24, 24, 0);
    assert_eq!(
        fx.sim.techno_limbo_with_rules(bggy, &fx.rules),
        ConcealOutcome::Concealed
    );
    let cargo = fx
        .sim
        .substrate
        .entities
        .get_mut(bfrt)
        .and_then(|t| t.passenger_role_mut_for_test().cargo_mut())
        .expect("transport cargo");
    assert!(cargo.can_accept(1.0), "cargo accepts the vehicle");
    cargo.board_forced_chain(&[(bggy, 1.0)]);
    fx.sim
        .substrate
        .entities
        .get_mut(bggy)
        .expect("passenger")
        .set_passenger_role_for_test(PassengerRole::inside_for_test(bfrt, true));

    let exit = (19u16, 20u16);
    let expected = exit;
    let spawn_elevation = fx
        .sim
        .substrate
        .entities
        .get(bggy)
        .unwrap()
        .barrel_elevation()
        .timer_start_frame();
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed_with_missions(&[bggy], 200);
    assert_eq!(order.len(), 1, "the vehicle left: {order:?}");
    assert_eq!(order[0].2, MissionId::from_known(MissionType::Move));
    assert_eq!(fx.facing(bfrt), 0x20);
    assert_eq!(fx.cell(bggy), expected, "placed on the FNPC cell");
    assert_eq!(fx.facing(bggy), 0xC0, "octant 6 * 32");

    let elevation = *fx
        .sim
        .substrate
        .entities
        .get(bggy)
        .unwrap()
        .barrel_elevation();
    assert!(elevation.timer_start_frame() > spawn_elevation);
    assert_eq!(elevation.destination(), 0x3800);
    let e = fx.sim.substrate.entities.get(bggy).expect("passenger");
    let dest = crate::sim::movement::movement_goal_cell(e).or(match e.navigation.nav_com() {
        Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => Some((rx, ry)),
        _ => None,
    });
    assert_ne!(
        dest,
        Some((18, 20)),
        "relaxed pass never targets the cell beyond"
    );
    assert!(
        dest.is_none_or(|d| d == expected),
        "Set_Destination got the FNPC slot, not the exit/beyond cell: {dest:?}"
    );
}

#[test]
fn exit_scorer_keeps_a_cell_with_three_allied_infantry_open() {
    let mut fx = Fixture::new(|_, _| false);
    for _ in 0..3 {
        let conscript = fx.spawn("E1", 19, 21, 0);
        assert!(fx.revealed(conscript));
    }
    let bfrt = fx.spawn("BFRT", 20, 20, 0);
    let pax = fx.board(bfrt, 1);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed(&pax, 200);
    assert_eq!(order.len(), 1, "the conscript left: {order:?}");
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .get(bfrt)
            .unwrap()
            .body_facing
            .destination(),
        0x2000,
        "state 0 selects octant 5 even with three allied infantry there"
    );
}

#[test]
fn vehicle_unload_scan_refuses_an_exit_two_levels_up() {
    let mut fx = Fixture::new(|_, _| false);
    let terrain = fx.sim.resolved_terrain.as_mut().unwrap();
    terrain.cell_mut_for_test(19, 21).unwrap().level = 2;
    let bfrt = fx.spawn("BFRT", 20, 20, 0x20);
    let pax = fx.board(bfrt, 1);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed(&pax, 200);
    assert_eq!(order.len(), 1, "the conscript left: {order:?}");
    assert_eq!(fx.facing(bfrt), 0x20, "state 0 still backs onto octant 5");
    assert_eq!(fx.cell(pax[0]), (19, 20), "octant 6, not the raised exit");
}

#[test]
fn vehicle_passenger_leaves_with_its_turret_on_the_exit_direction() {
    let ring_two = |x: u16, y: u16| (i32::from(x) - 20).abs().max((i32::from(y) - 20).abs()) == 2;
    let mut fx = Fixture::new(ring_two);
    fx.rules = rules_with_patch("[BGGY]\nTurret=yes\n");
    let bfrt = fx.spawn("BFRT", 20, 20, 0x20);
    let bggy = fx.spawn("BGGY", 24, 24, 0);
    assert_eq!(
        fx.sim.techno_limbo_with_rules(bggy, &fx.rules),
        ConcealOutcome::Concealed
    );
    let cargo = fx
        .sim
        .substrate
        .entities
        .get_mut(bfrt)
        .and_then(|t| t.passenger_role_mut_for_test().cargo_mut())
        .expect("transport cargo");
    assert!(cargo.can_accept(1.0), "cargo accepts the vehicle");
    cargo.board_forced_chain(&[(bggy, 1.0)]);
    fx.sim
        .substrate
        .entities
        .get_mut(bggy)
        .expect("passenger")
        .set_passenger_role_for_test(PassengerRole::inside_for_test(bfrt, true));
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed(&[bggy], 200);
    assert_eq!(order.len(), 1, "the vehicle left: {order:?}");
    assert_eq!(fx.cell(bggy), (19, 20));
    assert_eq!(fx.facing(bggy), 0xC0, "octant 6 * 32");
    let frame = fx.sim.session.binary_frame();
    let turret = fx
        .sim
        .substrate
        .entities
        .get(bggy)
        .and_then(|bggy| bggy.barrel_facing.as_ref())
        .expect("a Turret= unit has a turret facing")
        .current(frame);
    assert_eq!(turret, 0xC000, "the turret faces the exit too");
}

#[test]
fn vehicle_unload_scan_judges_the_far_cell_from_the_transport_height() {
    let mut fx = Fixture::new(|_, _| false);
    let terrain = fx.sim.resolved_terrain.as_mut().unwrap();
    terrain.cell_mut_for_test(20, 20).unwrap().slope_type = 1;
    for (x, y) in [(19, 21), (18, 22)] {
        terrain.cell_mut_for_test(x, y).unwrap().level = 1;
    }
    let bfrt = fx.spawn("BFRT", 20, 20, 0x20);
    let pax = fx.board(bfrt, 1);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed(&pax, 200);
    assert_eq!(order.len(), 1, "the conscript left: {order:?}");
    assert_eq!(fx.cell(pax[0]), (19, 20), "octant 6, not the step up");
}

#[test]
fn relaxed_pass_takes_an_exit_whose_far_cell_is_off_the_map() {
    let ring_two = |x: u16, y: u16| (i32::from(x) - 1).abs().max((i32::from(y) - 20).abs()) == 2;
    let mut fx = Fixture::new(ring_two);
    let bfrt = fx.spawn("BFRT", 1, 20, 0x20);
    let pax = fx.board(bfrt, 1);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed(&pax, 200);
    assert_eq!(order.len(), 1, "the conscript left: {order:?}");
    assert_eq!(fx.cell(pax[0]), (0, 20));
}

#[test]
fn vehicle_unload_scan_refuses_exits_outside_the_playfield() {
    let mut fx = Fixture::new(|_, _| false);
    fx.sim
        .set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 0,
            off_fc: -1,
            off_100: -100,
            off_104: 100,
            off_108: 200,
        }));
    let bfrt = fx.spawn("BFRT", 20, 20, 0);
    let pax = fx.board(bfrt, 1);
    fx.sim
        .substrate
        .entities
        .get_mut(pax[0])
        .expect("passenger")
        .set_in_playfield(true);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed(&pax, 200);
    assert_eq!(order.len(), 1, "the conscript left: {order:?}");
    assert_eq!(fx.cell(pax[0]), (19, 19), "octant 7's exit");
}

#[test]
fn vehicle_passenger_off_the_playfield_exit_lands_on_raised_in_playfield_ground() {
    let mut fx = Fixture::new(|_, _| false);
    fx.sim
        .set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 0,
            off_fc: -1,
            off_100: -100,
            off_104: 100,
            off_108: 200,
        }));
    let terrain = fx.sim.resolved_terrain.as_mut().unwrap();
    for (x, y) in [(19, 20), (20, 21)] {
        terrain.cell_mut_for_test(x, y).unwrap().level = 2;
    }
    let bfrt = fx.spawn("BFRT", 20, 20, 0);
    let bggy = fx.spawn("BGGY", 24, 24, 0);
    assert_eq!(
        fx.sim.techno_limbo_with_rules(bggy, &fx.rules),
        ConcealOutcome::Concealed
    );
    let cargo = fx
        .sim
        .substrate
        .entities
        .get_mut(bfrt)
        .and_then(|t| t.passenger_role_mut_for_test().cargo_mut())
        .expect("transport cargo");
    assert!(cargo.can_accept(1.0), "cargo accepts the vehicle");
    cargo.board_forced_chain(&[(bggy, 1.0)]);
    fx.sim
        .substrate
        .entities
        .get_mut(bggy)
        .expect("passenger")
        .set_passenger_role_for_test(PassengerRole::inside_for_test(bfrt, true));
    fx.sim
        .substrate
        .entities
        .get_mut(bggy)
        .expect("passenger")
        .set_in_playfield(false);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed_with_missions(&[bggy], 200);
    assert_eq!(order.len(), 1, "the vehicle left: {order:?}");
    let cell = fx.cell(bggy);
    assert!(
        [(19, 20), (20, 21)].contains(&cell),
        "placed on raised in-playfield ground, not the exit: {cell:?}"
    );
}

fn set_altitude(fx: &mut Fixture, id: u64, altitude: i32) {
    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.resolved_terrain,
        id,
        altitude,
    );
}

fn handler_state(fx: &Fixture, id: u64) -> u32 {
    fx.sim
        .substrate
        .entities
        .get(id)
        .expect("entity")
        .mission
        .handler_state()
}

#[test]
fn descending_nighthawk_draws_no_scenario_rng_until_it_ejects() {
    let mut fx = Fixture::new(|_, _| false);
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let pax = fx.board(shad, 2);
    set_altitude(&mut fx, shad, 600);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));

    let before = fx.sim.scenario_rng.state();
    crate::sim::aircraft::dispatch_mission(&mut fx.sim, shad, &fx.rules, &mut Default::default());
    let session = &mut *fx.sim.session;
    session.set_binary_frame_for_test(session.binary_frame() + 1);
    assert_eq!(handler_state(&fx, shad), super::AIR_STATE_WAIT_STOP);
    assert_ne!(
        fx.sim.scenario_rng.state(),
        before,
        "state-0 epilogue draws once"
    );

    let mut altitude = 600;
    let mut airborne_draws = 0;
    while altitude > 0 {
        altitude -= 20;
        set_altitude(&mut fx, shad, altitude);
        let before = fx.sim.scenario_rng.state();
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        if fx.sim.scenario_rng.state() != before {
            airborne_draws += 1;
        }
        if altitude > 0 {
            assert_eq!(handler_state(&fx, shad), super::AIR_STATE_WAIT_STOP);
            assert_eq!(fx.cargo_ids(shad).len(), 2, "nothing leaves mid-air");
        }
    }
    assert_eq!(airborne_draws, 0, "state 2 polls without an epilogue draw");

    assert_eq!(handler_state(&fx, shad), super::AIR_STATE_EJECT);
    assert_eq!(fx.cargo_ids(shad).len(), 2);
    let before = fx.sim.scenario_rng.state();
    crate::sim::aircraft::dispatch_mission(&mut fx.sim, shad, &fx.rules, &mut Default::default());
    assert!(
        fx.revealed(pax[1]),
        "cargo head ejected on the state-3 dispatch"
    );
    assert_ne!(
        fx.sim.scenario_rng.state(),
        before,
        "state-3 epilogue draws"
    );
}

#[test]
fn unit_unload_waits_on_the_locomotors_is_moving() {
    let run = |setup: &dyn Fn(&mut crate::sim::game_entity::GameEntity)| {
        let mut fx = Fixture::new(|_, _| false);
        let bfrt = fx.spawn("BFRT", 20, 20, 0x40);
        fx.board(bfrt, 1);
        setup(fx.sim.substrate.entities.get_mut(bfrt).expect("transport"));
        let delay = super::unit_mission_unload(
            &mut fx.sim,
            &fx.rules,
            bfrt,
            &mut crate::sim::world::FrameEffects::default(),
        );
        (delay, handler_state(&fx, bfrt))
    };
    let waiting = (super::WAIT_MOVING_FRAMES, super::STATE_PICK_EXIT);
    assert_ne!(run(&|_| {}), waiting, "a standing transport unloads");
    assert_eq!(
        run(&|e| {
            {
                let loco = e.locomotor.as_mut().unwrap();
                assert!(loco.ensure_installed_track_state());
                assert!(loco.store_track_destination(
                    crate::sim::movement::track_process::TrackFamily::Drive,
                    Some(crate::sim::components::DriveCoord::cell(25, 20, 0))
                ));
            };
            e.foot_speed.set_speed_fraction(SIM_ZERO);
        }),
        waiting,
        "a Drive with a destination waits before it has any speed"
    );
}

#[test]
fn jumpjet_transport_unload_waits_on_the_moving_byte_in_the_hold() {
    let run = |moving: bool| {
        let mut fx = Fixture::new(|_, _| false);
        let hind = fx.spawn("HIND", 20, 20, 0x40);
        fx.board(hind, 1);
        set_altitude(&mut fx, hind, 500);
        let runtime = fx
            .sim
            .substrate
            .entities
            .get_mut(hind)
            .and_then(|e| e.locomotor.as_mut())
            .and_then(|loco| loco.jumpjet_runtime_mut())
            .expect("Jumpjet runtime");
        *runtime = runtime
            .clone()
            .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD)
            .with_moving_for_test(moving);
        let delay = super::unit_mission_unload(
            &mut fx.sim,
            &fx.rules,
            hind,
            &mut crate::sim::world::FrameEffects::default(),
        );
        (delay, handler_state(&fx, hind))
    };
    let waiting = (super::WAIT_MOVING_FRAMES, super::STATE_PICK_EXIT);
    assert_eq!(run(true), waiting, "holding with the moving byte set waits");
    assert_ne!(run(false), waiting, "holding with it clear does not");
}

#[test]
fn jumpjet_transport_ordered_to_unload_in_flight_lands_first() {
    let mut fx = Fixture::new(|_, _| false);
    let hind = fx.spawn("HIND", 8, 20, 0x40);
    let pax = fx.board(hind, 2);
    assert!(fx.apply(Command::Move {
        entity_id: hind,
        target_rx: 36,
        target_ry: 20,
    }));
    let altitude = |fx: &Fixture| {
        crate::sim::movement::air_movement::current_fly_height(
            fx.sim.substrate.entities.get(hind).expect("aircraft"),
            fx.sim.resolved_terrain.as_ref(),
        )
    };
    for _ in 0..150 {
        fx.tick();
    }
    let ordered_at = fx.cell(hind);
    assert!(altitude(&fx) > 0, "in flight");
    assert!(fx.apply(Command::UnloadPassengers { transport_id: hind }));
    let mut landed_reveals = 0;
    for _ in 0..600 {
        fx.tick();
        let out = pax.iter().filter(|&&id| fx.revealed(id)).count();
        if out > landed_reveals {
            assert_eq!(altitude(&fx), 0, "a passenger left in the air");
            landed_reveals = out;
        }
        if out == pax.len() {
            break;
        }
    }
    let unloaded_at = fx.cell(hind);
    assert_eq!(landed_reveals, pax.len());
    assert!(
        unloaded_at.0 <= ordered_at.0 + 2,
        "unloaded at {unloaded_at:?}, ordered at {ordered_at:?}"
    );
}

#[test]
fn unload_order_stops_a_driving_transport_where_it_is() {
    let mut fx = Fixture::new(|_, _| false);
    let bfrt = fx.spawn("BFRT", 6, 20, 0x40);
    let pax = fx.board(bfrt, 2);
    assert!(fx.apply(Command::Move {
        entity_id: bfrt,
        target_rx: 36,
        target_ry: 20,
    }));
    for _ in 0..40 {
        fx.tick();
    }
    let ordered_at = fx.cell(bfrt);
    assert!(
        ordered_at.0 > 6 && ordered_at.0 < 30,
        "under way at {ordered_at:?}"
    );
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));
    let transport = fx.sim.substrate.entities.get(bfrt).expect("transport");
    assert!(
        transport.navigation.nav_com().is_none(),
        "the order nulls the NavCom"
    );
    assert_eq!(fx.run_until_revealed(&pax, 400).len(), 2);
    let unloaded_at = fx.cell(bfrt);
    assert!(
        unloaded_at.0 <= ordered_at.0 + 2,
        "unloaded at {unloaded_at:?}, ordered at {ordered_at:?}"
    );
}

#[test]
fn landed_aircraft_transport_unload_asks_the_locomotor() {
    let run = |setup: &dyn Fn(&mut crate::sim::game_entity::GameEntity)| {
        let mut fx = Fixture::new(|_, _| false);
        let shad = fx.spawn("SHAD", 20, 20, 0);
        fx.board(shad, 2);
        set_altitude(&mut fx, shad, 600);
        assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        assert_eq!(handler_state(&fx, shad), super::AIR_STATE_WAIT_STOP);
        set_altitude(&mut fx, shad, 0);
        setup(fx.sim.substrate.entities.get_mut(shad).expect("aircraft"));

        for _ in 0..120 {
            crate::sim::aircraft::dispatch_mission(
                &mut fx.sim,
                shad,
                &fx.rules,
                &mut Default::default(),
            );
            let session = &mut *fx.sim.session;
            session.set_binary_frame_for_test(session.binary_frame() + 1);
            if handler_state(&fx, shad) != super::AIR_STATE_WAIT_STOP {
                break;
            }
        }
        handler_state(&fx, shad)
    };
    assert_eq!(
        run(&|_| {}),
        super::AIR_STATE_EJECT,
        "a still landed aircraft transport ejects"
    );
    assert_eq!(
        run(&|e| {
            let runtime = e
                .locomotor
                .as_mut()
                .and_then(|loco| loco.jumpjet_runtime_mut())
                .expect("Jumpjet runtime");
            *runtime = runtime.clone().with_moving_for_test(true);
        }),
        super::AIR_STATE_WAIT_STOP,
        "a moving Jumpjet keeps it waiting"
    );
}

#[test]
fn nighthawk_failed_ejection_keeps_cargo_and_leaves_for_guard() {
    let mut fx = Fixture::new(|_, _| false);
    let blockers: Vec<u64> = (0..3).map(|_| fx.spawn("E1", 20, 20, 0)).collect();
    let spots: Vec<Option<u8>> = blockers
        .iter()
        .map(|&id| {
            fx.sim
                .substrate
                .entities
                .get(id)
                .expect("blocker")
                .sub_cell()
        })
        .collect();
    assert_eq!(
        spots.iter().flatten().count(),
        3,
        "three functional sub-cells taken: {spots:?}"
    );
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let pax = fx.board(shad, 2);

    let held = fx.cargo_ids(shad);
    assert_eq!(held, pax.iter().rev().copied().collect::<Vec<_>>());
    set_altitude(&mut fx, shad, 0);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));

    crate::sim::aircraft::dispatch_mission(&mut fx.sim, shad, &fx.rules, &mut Default::default());
    assert_eq!(handler_state(&fx, shad), super::AIR_STATE_EJECT);

    for _ in 0..20 {
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
        if fx.mission(shad) == MissionId::from_known(MissionType::Guard) {
            break;
        }
    }
    assert_eq!(
        fx.mission(shad),
        MissionId::from_known(MissionType::Guard),
        "one failed attempt leaves for Guard"
    );
    assert_eq!(fx.mission_queued(shad), MissionId::NONE);
    assert_eq!(
        fx.cargo_ids(shad),
        held,
        "hold order retained after the refusal"
    );
    assert!(
        pax.iter().all(|&id| !fx.revealed(id)),
        "nobody left the hold"
    );

    let before = fx.sim.scenario_rng.state();
    for _ in 0..60 {
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
    }
    assert_eq!(
        fx.sim.scenario_rng.state(),
        before,
        "no further Unload draws"
    );
    assert_eq!(fx.cargo_ids(shad), held, "cargo still retained");
}

#[test]
fn nighthawk_passenger_is_refused_by_an_enemy_in_the_aircraft_cell() {
    use crate::sim::house_state::HouseState;

    let mut fx = Fixture::new(|_, _| false);
    let owners: Vec<_> = [OWNER, "Russians"]
        .into_iter()
        .map(|name| {
            let owner = fx.sim.interner.intern(name);
            fx.sim
                .houses
                .register(HouseState::new(owner, 0, None, true, 0, 10));
            owner
        })
        .collect();
    fx.sim.houses.reorder_for_test(&owners);
    fx.sim
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let enemy = fx
        .sim
        .spawn_object("E1", "Russians", 20, 20, 0, &fx.rules)
        .expect("enemy conscript");
    assert!(fx.revealed(enemy));
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let pax = fx.board(shad, 1);
    set_altitude(&mut fx, shad, 0);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));

    for _ in 0..40 {
        let session = &mut *fx.sim.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        crate::sim::aircraft::dispatch_mission(
            &mut fx.sim,
            shad,
            &fx.rules,
            &mut Default::default(),
        );
        if fx.mission(shad) == MissionId::from_known(MissionType::Guard) {
            break;
        }
    }
    assert_eq!(
        fx.mission(shad),
        MissionId::from_known(MissionType::Guard),
        "the refused ejection leaves for Guard"
    );
    assert_eq!(fx.cargo_ids(shad), pax, "the passenger stays in the hold");
    assert!(!fx.revealed(pax[0]));
}

#[test]
fn cargo_departure_ground_reveal_rejection_preserves_route_retry_state() {
    use crate::sim::movement::locomotor::MovementLayer;
    for aircraft in [false, true] {
        for already_revealed in [false, true] {
            let mut fx = Fixture::new(|_, _| false);
            let transport = fx.spawn(if aircraft { "SHAD" } else { "FV" }, 20, 20, 0);
            let passenger = fx.board(transport, 1)[0];
            let peer = fx.spawn("E1", 30, 30, 0);
            if already_revealed {
                assert!(matches!(
                    fx.sim.reveal(passenger),
                    crate::sim::world::RevealOutcome::Revealed { .. }
                ));
            } else {

                fx.sim
                    .substrate
                    .entities
                    .get_mut(passenger)
                    .unwrap()
                    .lifecycle
                    .set_cell_marked_for_test(true);
            }
            fx.sim
                .substrate
                .entities
                .get_mut(peer)
                .unwrap()
                .mark_live_contact_with(passenger);
            {
                let carrier = fx.sim.substrate.entities.get_mut(transport).unwrap();
                carrier.set_gunner_selection_for_test(99, -1);
                let cargo = carrier.passenger_role_mut_for_test().cargo_mut().unwrap();

                let mut sizes = cargo.passenger_sizes().to_vec();
                sizes[0] = 7.0;
                cargo.set_passenger_sizes_for_test(sizes);
            }
            let held = serde_json::to_value(
                fx.sim
                    .substrate
                    .entities
                    .get(transport)
                    .unwrap()
                    .passenger_role()
                    .cargo(),
            )
            .unwrap();
            let rng_before = fx.sim.scenario_rng.state();
            if aircraft {
                assert!(
                    super::eject_from_aircraft(
                        &mut fx.sim,
                        &fx.rules,
                        None,
                        transport,
                        &mut crate::sim::world::FrameEffects::default()
                    )
                    .is_none()
                );
            } else {
                assert!(matches!(
                    super::eject_head_passenger(
                        &mut fx.sim,
                        &fx.rules,
                        transport,
                        &mut crate::sim::world::FrameEffects::default(),
                    ),
                    super::EjectOutcome::Failed
                ));
            }
            let carrier = fx.sim.substrate.entities.get(transport).unwrap();
            assert_eq!(
                serde_json::to_value(carrier.passenger_role().cargo()).unwrap(),
                held
            );
            assert_eq!(
                (
                    carrier.current_weapon_number(),
                    carrier.current_turret_index()
                ),
                if aircraft { (99, -1) } else { (1, 2) }
            );
            let pax = fx.sim.substrate.entities.get(passenger).unwrap();
            assert_eq!(pax.passenger_role().inside_transport_id(), Some(transport));
            assert!(pax.lifecycle.in_limbo());
            assert_eq!(pax.lifecycle.cell_marked(), !already_revealed);
            assert!(!pax.seldom.in_logic_vector.is_member());
            assert_eq!(
                pax.locomotor.as_ref().unwrap().layer(),
                MovementLayer::Ground
            );
            assert_eq!(
                fx.sim
                    .substrate
                    .entities
                    .get(peer)
                    .unwrap()
                    .has_live_contact_with(passenger),
                !already_revealed
            );
            assert!(
                fx.sim
                    .sound_events
                    .iter()
                    .all(|event| !matches!(event, SimSoundEvent::VocAtCoord { .. }))
            );

            assert_ne!(fx.sim.scenario_rng.state(), rng_before);
            println!(
                "CARGO_TRACE ground {aircraft} {already_revealed} {:?} {:?} {:?}",
                fx.sim.scenario_rng.state(),
                held,
                pax.position
            );
        }
    }
}
