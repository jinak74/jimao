use super::*;
use crate::sim::world::command_schedule::adjust_staged_megamission_destinations;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;

fn stacking_world(size: u16) -> Option<(Simulation, RuleSet, PathGrid)> {
    let rules = crate::rules::retail_ini_fixture::retail_rulesmd_rules()?;
    Some(stacking_navigation_world(rules, size))
}

fn stacking_navigation_world(rules: RuleSet, size: u16) -> (Simulation, RuleSet, PathGrid) {
    let mut sim = Simulation::new();
    *sim.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
        base: i32::from(size),
        off_fc: -256,
        off_100: -256,
        off_104: 512,
        off_108: 512,
    });
    *sim.playfield_size_height = Some(i32::from(size));
    *sim.resolved_terrain = Some(gsi_04_10_clear_terrain(size, size));
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        sim.resolved_terrain.as_ref(),
        sim.bridge_state.as_ref(),
        sim.overlay_grid.as_ref(),
        &rules
    ));
    let grid = PathGrid::clone(&path_grid_snapshot(&sim.path_grid).expect("navigation built"));
    (sim, rules, grid)
}

fn spawn_tanks(sim: &mut Simulation, rules: &RuleSet, cells: &[(u16, u16)]) -> Vec<u64> {
    cells
        .iter()
        .map(|&(cx, cy)| {
            sim.spawn_object("MTNK", "Americans", cx, cy, 64, rules)
                .expect("tank spawns")
        })
        .collect()
}

fn longest_stationary_run_while_ordered(series: &[(bool, (u16, u16))]) -> usize {
    let mut longest = 0usize;
    let mut open = 0usize;
    let mut previous: Option<(u16, u16)> = None;
    for &(ordered, cell) in series {
        if ordered && previous == Some(cell) {
            open += 1;
            longest = longest.max(open);
        } else {
            open = 0;
        }
        previous = Some(cell);
    }
    longest
}

#[test]
fn crusher_does_not_freeze_in_front_of_infantry() {
    for enemy_infantry in [false, true] {
        let Some((mut sim, rules, grid)) = stacking_world(24) else {
            return;
        };

        let infantry_owner = if enemy_infantry {
            "Russians"
        } else {
            "Americans"
        };
        let blocker = sim
            .spawn_object("E1", infantry_owner, 10, 10, 0, &rules)
            .expect("infantry spawns");
        let tank = sim
            .spawn_object("MTNK", "Americans", 6, 10, 64, &rules)
            .expect("tank spawns");

        let cmd = cmd_envelope(&sim, "Americans", 1, move_command(tank, (16, 10)));
        let _ = sim.advance_tick(&[cmd], Some(&rules), Some(&grid), None, 100);

        if let Some(house) = sim
            .interner
            .get(infantry_owner)
            .and_then(|id| sim.houses.get_mut(&id))
        {
            house.set_is_human_for_test(true);
        }

        let mut series: Vec<(bool, (u16, u16))> = Vec::new();
        let mut arrived_at: Option<u64> = None;
        let mut entered_blocker_cell: Option<u64> = None;
        for tick in 0..600u64 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
            let Some(e) = sim.substrate.entities.get(tank) else {
                break;
            };
            let cell = (e.position.rx(), e.position.ry());
            series.push((
                crate::sim::movement::motion_query::is_moving(&e) == Some(true),
                cell,
            ));
            if cell == (10, 10) && entered_blocker_cell.is_none() {
                entered_blocker_cell = Some(tick);
            }
            if cell == (16, 10) && arrived_at.is_none() {
                arrived_at = Some(tick);
            }
        }

        let stall = longest_stationary_run_while_ordered(&series);
        println!(
            "--- crusher_does_not_freeze_in_front_of_infantry (enemy={enemy_infantry}) ---\n    \
             tank: {}\n    blocker: {}\n    longest ordered-but-stationary run = {stall} tick(s); \
             arrived_at = {arrived_at:?}; entered (10,10) at {entered_blocker_cell:?}",
            stacking_motion_state(&sim, tank),
            stacking_motion_state(&sim, blocker),
        );

        assert_eq!(
            entered_blocker_cell.is_some(),
            enemy_infantry,
            "the crusher entered the infantry's cell (10,10) only with an enemy \
             (enemy_infantry={enemy_infantry}): {}",
            stacking_motion_state(&sim, tank)
        );

        assert!(
            stall < 300,
            "crusher sat still for {stall} consecutive ticks while still ordered \
             (enemy_infantry={enemy_infantry}) — this is the permanent-refusal freeze"
        );
        assert!(
            arrived_at.is_some(),
            "crusher never reached (16,10) with enemy_infantry={enemy_infantry}: {}",
            stacking_motion_state(&sim, tank)
        );

        let unit_lost_lines = sim
            .sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::UnitLost { .. }))
            .count();
        assert_eq!(
            unit_lost_lines, 0,
            "a crush kill must not announce \"Unit lost\" (enemy_infantry={enemy_infantry})"
        );
    }
}

#[test]
fn turning_mover_with_an_occupied_endpoint_still_makes_progress() {
    let Some((mut sim, rules, grid)) = stacking_world(24) else {
        return;
    };

    let parked = sim
        .spawn_object("MTNK", "Americans", 11, 9, 64, &rules)
        .expect("parked tank spawns");
    let mover = sim
        .spawn_object("MTNK", "Americans", 10, 10, 64, &rules)
        .expect("mover spawns");

    let cmd = cmd_envelope(&sim, "Americans", 1, move_command(mover, (10, 4)));
    let _ = sim.advance_tick(&[cmd], Some(&rules), Some(&grid), None, 100);

    let mut series: Vec<(bool, (u16, u16))> = Vec::new();
    let mut arrived_at: Option<u64> = None;
    for tick in 0..600u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        let Some(e) = sim.substrate.entities.get(mover) else {
            break;
        };
        let cell = (e.position.rx(), e.position.ry());
        series.push((
            crate::sim::movement::motion_query::is_moving(&e) == Some(true),
            cell,
        ));
        if cell == (10, 4) && arrived_at.is_none() {
            arrived_at = Some(tick);
        }
    }

    let stall = longest_stationary_run_while_ordered(&series);
    println!(
        "--- turning_mover_with_an_occupied_endpoint_still_makes_progress ---\n    \
         mover: {}\n    parked: {}\n    longest ordered-but-stationary run = {stall}; \
         arrived_at = {arrived_at:?}",
        stacking_motion_state(&sim, mover),
        stacking_motion_state(&sim, parked),
    );

    assert!(
        stall < 300,
        "mover sat still for {stall} consecutive ticks while still ordered — \
         the endpoint refusal is not resolvable by its own dispatch"
    );
    assert!(
        arrived_at.is_some(),
        "mover never reached (10,4): {}",
        stacking_motion_state(&sim, mover)
    );
    let m = sim.substrate.entities.get(mover).expect("mover alive");
    let p = sim.substrate.entities.get(parked).expect("parked alive");
    assert_ne!(
        (m.position.rx(), m.position.ry()),
        (p.position.rx(), p.position.ry()),
        "two ground vehicles must never rest on the same cell"
    );
}

#[test]
fn parked_friendly_on_the_route_is_scattered_out_of_the_way() {
    let Some((mut sim, rules, _)) = stacking_world(24) else {
        return;
    };

    const PARKED_AT: (u16, u16) = (12, 8);
    const DESTINATION: (u16, u16) = (18, 8);

    {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
        let rock = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            hover: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        let terrain = sim.resolved_terrain.as_mut().expect("stacking terrain");
        for ry in (0..24).filter(|&ry| ry != PARKED_AT.1) {
            let cell = terrain
                .cell_mut_for_test(PARKED_AT.0, ry)
                .expect("wall cell");
            cell.land_type = LandType::Rock.as_index();
            cell.speed_costs = rock;
            cell.zone_type = zone_class::IMPASSABLE;
            cell.ground_walk_blocked = true;
            cell.base_ground_walk_blocked = true;
            cell.base_build_blocked = true;
            cell.base_land_type = LandType::Rock.as_index();
            cell.base_speed_costs = rock;
        }
    }
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        sim.resolved_terrain.as_ref(),
        sim.bridge_state.as_ref(),
        sim.overlay_grid.as_ref(),
        &rules
    ));
    let grid = PathGrid::clone(&path_grid_snapshot(&sim.path_grid).expect("navigation rebuilt"));

    let mover = sim
        .spawn_object("MTNK", "Americans", 6, 8, 64, &rules)
        .expect("mover spawns");

    let cmd = cmd_envelope(&sim, "Americans", 1, move_command(mover, DESTINATION));
    let _ = sim.advance_tick(&[cmd], Some(&rules), Some(&grid), None, 100);

    let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);

    let route: Vec<(u16, u16)> = sim
        .substrate
        .entities
        .get(mover)
        .map(|m| found_route(m, (6, 8)))
        .unwrap_or_default();
    assert!(
        route.contains(&PARKED_AT),
        "fixture precondition: {PARKED_AT:?} must lie on the mover's route {route:?}"
    );

    let parked = sim
        .spawn_object("MTNK", "Americans", PARKED_AT.0, PARKED_AT.1, 64, &rules)
        .expect("parked tank spawns");

    let mut series: Vec<(bool, (u16, u16))> = Vec::new();
    let mut blocker_left_at: Option<u64> = None;
    let mut arrived_at: Option<u64> = None;
    for tick in 0..400u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        if let Some(b) = sim.substrate.entities.get(parked)
            && (b.position.rx(), b.position.ry()) != PARKED_AT
            && blocker_left_at.is_none()
        {
            blocker_left_at = Some(tick);
        }
        let Some(m) = sim.substrate.entities.get(mover) else {
            break;
        };
        let cell = (m.position.rx(), m.position.ry());
        series.push((
            crate::sim::movement::motion_query::is_moving(&m) == Some(true),
            cell,
        ));
        if cell == DESTINATION && arrived_at.is_none() {
            arrived_at = Some(tick);
        }
    }

    let stall = longest_stationary_run_while_ordered(&series);
    println!(
        "--- parked_friendly_on_the_route_is_scattered_out_of_the_way ---
             route: {route:?}
    mover: {}
    parked: {}
             blocker left {PARKED_AT:?} at {blocker_left_at:?}; arrived_at = {arrived_at:?}; \
             longest ordered-but-stationary run = {stall}",
        stacking_motion_state(&sim, mover),
        stacking_motion_state(&sim, parked),
    );

    assert!(
        blocker_left_at.is_some(),
        "the parked friendly never left {PARKED_AT:?}, so nothing ever reached the \
         code-6 scatter: {}",
        stacking_motion_state(&sim, parked)
    );
    assert!(
        arrived_at.is_some(),
        "the mover never reached its ordered destination {DESTINATION:?}: {}",
        stacking_motion_state(&sim, mover)
    );
}

fn unit_route_beside_building(
    building: &str,
    origin: (u16, u16),
    goal: (u16, u16),
    contact: bool,
) -> Option<Vec<(u16, u16)>> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let (mut sim, rules, _) = stacking_navigation_world(rules, 24);
    let building_id = sim
        .spawn_object(building, "Americans", origin.0, origin.1, 0, &rules)
        .expect("building spawns");
    let tank = sim
        .spawn_object("MTNK", "Americans", 4, 7, 64, &rules)
        .expect("tank spawns");
    if contact {
        let e = sim.substrate.entities.get_mut(tank).unwrap();
        e.seldom.radio_contacts.insert(building_id);
    }
    let grid = PathGrid::clone(&path_grid_snapshot(&sim.path_grid).expect("navigation built"));
    sim.substrate
        .mission_assign_exact(tank, MissionId::from_known(MissionType::Move), 0)
        .unwrap();
    sim.assign_destination_represented(
        tank,
        Some(crate::sim::components::NavTargetRef::cell(goal.0, goal.1)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(building_id),
        contact,
        "the class destination preserves the supplied contact"
    );
    let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
    let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
    Some(
        sim.substrate
            .entities
            .get(tank)
            .map(|m| found_route(m, (4, 7)))
            .unwrap_or_default(),
    )
}

fn found_route(e: &GameEntity, start: (u16, u16)) -> Vec<(u16, u16)> {
    if crate::sim::movement::motion_query::is_moving(&e) != Some(true)
        || e.navigation.path_replay().directions().is_empty()
    {
        return Vec::new();
    }
    e.navigation.path_replay().installed_cells(start)
}

#[test]
fn unit_search_enters_a_contacted_factory_east_of_its_impassable_rows() {
    let origin = (10, 6);
    let goal = (14, 7);
    let on_factory = |&(x, y): &(u16, u16)| (10..=13).contains(&x) && (6..=8).contains(&y);
    let Some(apart) = unit_route_beside_building("GAWEAP", origin, goal, false) else {
        return;
    };
    assert!(
        !apart.iter().any(on_factory),
        "no contact: the route stays off the factory: {apart:?}"
    );
    let contacted = unit_route_beside_building("GAWEAP", origin, goal, true).unwrap();
    assert_eq!(
        contacted.last(),
        Some(&goal),
        "contact: the route reaches the exit Cell: {contacted:?}"
    );
    assert!(
        contacted.iter().any(on_factory),
        "contact: the route crosses the factory: {contacted:?}"
    );
    assert!(
        !contacted
            .iter()
            .any(|&(x, y)| x == origin.0 && (6..=8).contains(&y)),
        "the impassable west row still blocks: {contacted:?}"
    );
}

#[test]
fn unit_search_enters_a_repair_pad_east_of_its_impassable_rows() {
    let origin = (12, 6);
    let goal = (13, 7);
    let Some(route) = unit_route_beside_building("GADEPT", origin, goal, false) else {
        return;
    };
    assert_eq!(route.last(), Some(&goal), "route onto the pad: {route:?}");
    assert!(
        !route
            .iter()
            .any(|&(x, y)| x == origin.0 && (6..=8).contains(&y)),
        "the impassable west row still blocks: {route:?}"
    );
}

fn stacking_cells(sim: &Simulation, ids: &[u64]) -> Vec<(u64, u16, u16)> {
    ids.iter()
        .filter_map(|&id| {
            sim.substrate
                .entities
                .get(id)
                .map(|e| (id, e.position.rx(), e.position.ry()))
        })
        .collect()
}

fn stacking_duplicates(cells: &[(u64, u16, u16)]) -> BTreeMap<(u16, u16), Vec<u64>> {
    let mut by_cell: BTreeMap<(u16, u16), Vec<u64>> = BTreeMap::new();
    for &(id, rx, ry) in cells {
        by_cell.entry((rx, ry)).or_default().push(id);
    }
    by_cell.retain(|_, ids| ids.len() > 1);
    by_cell
}

fn stacking_cell_state(sim: &Simulation, rx: u16, ry: u16) -> String {
    let list: Vec<(u64, MovementLayer, Option<u8>, bool)> = sim
        .substrate
        .occupancy
        .get(rx, ry)
        .map(|o| {
            o.occupants
                .iter()
                .map(|c| (c.entity_id, c.layer, c.sub_cell, c.is_building))
                .collect()
        })
        .unwrap_or_default();
    format!(
        "({rx},{ry}) object_list={list:?} raw_ground=0x{:02X}",
        sim.substrate.raw_cell_occupation.ground_bits(rx, ry),
    )
}

fn stacking_motion_state(sim: &Simulation, id: u64) -> String {
    let Some(e) = sim.substrate.entities.get(id) else {
        return "<gone>".to_string();
    };
    let motion = match crate::sim::movement::motion_query::is_moving(e) {
        Some(false) | None => format!(
            "id={id} at ({},{}) sub=({},{}) stopped",
            e.position.rx(),
            e.position.ry(),
            e.position.sub_x(),
            e.position.sub_y()
        ),
        Some(true) => format!(
            "id={id} at ({},{}) sub=({},{}) route_ahead={:?} words_left={} goal={:?}",
            e.position.rx(),
            e.position.ry(),
            e.position.sub_x(),
            e.position.sub_y(),
            e.navigation.path_replay().route_cells(),
            e.navigation.path_replay().remaining_directions().len(),
            crate::sim::movement::movement_goal_cell(e)
        ),
    };
    format!(
        "{motion} nav={:?} drive={:?} foot={:?} mission={:?} marked={} occupation={}",
        e.navigation.nav_com(),
        retained_drive(e).cloned(),
        e.foot_speed,
        e.mission.current(),
        e.lifecycle.cell_marked(),
        e.foot_occupation_enabled()
    )
}

fn stacking_lepton_pos(sim: &Simulation, id: u64) -> Option<(i64, i64)> {
    sim.substrate.entities.get(id).map(|e| {
        (
            i64::from(e.position.rx()) * 256 + i64::from(e.position.sub_x().to_num::<i32>()),
            i64::from(e.position.ry()) * 256 + i64::from(e.position.sub_y().to_num::<i32>()),
        )
    })
}

fn stacking_gap(sim: &Simulation, a: u64, b: u64) -> Option<i64> {
    let (ax, ay) = stacking_lepton_pos(sim, a)?;
    let (bx, by) = stacking_lepton_pos(sim, b)?;
    let dx = ax - bx;
    let dy = ay - by;
    Some((((dx * dx + dy * dy) as f64).sqrt()) as i64)
}

fn stacking_min_gap(sim: &Simulation, ids: &[u64]) -> Option<(u64, u64, i64)> {
    let mut worst: Option<(u64, u64, i64)> = None;
    for i in 0..ids.len() {
        for j in (i + 1)..ids.len() {
            let Some(gap) = stacking_gap(sim, ids[i], ids[j]) else {
                continue;
            };
            if worst.is_none_or(|(_, _, best)| gap < best) {
                worst = Some((ids[i], ids[j], gap));
            }
        }
    }
    worst
}

fn stacking_min_gap_within_shared_cell(sim: &Simulation, ids: &[u64]) -> Option<(u64, u64, i64)> {
    let mut worst: Option<(u64, u64, i64)> = None;
    for (_, members) in stacking_duplicates(&stacking_cells(sim, ids)) {
        for i in 0..members.len() {
            for j in (i + 1)..members.len() {
                let Some(gap) = stacking_gap(sim, members[i], members[j]) else {
                    continue;
                };
                if worst.is_none_or(|(_, _, best)| gap < best) {
                    worst = Some((members[i], members[j], gap));
                }
            }
        }
    }
    worst
}

const VISIBLE_OVERLAP_LEPTONS: i64 = 128;

const REPORTED_HEADON_OVERLAP_LEPTONS: i64 = 38;
const REPORTED_SUSTAINED_OVERLAP_TICKS: usize = 31;

const SUSTAINED_OVERLAP_TICK_BOUND: usize =
    crate::sim::components::FootPathRuntime::RETRY_RELOAD as usize;

#[derive(Default)]
struct StackingWatch {

    closest: Option<(u64, u64, i64, u64)>,

    closest_in_cell: Option<(u64, u64, i64, u64)>,

    series: Vec<(u64, i64)>,

    longest_close_run: usize,
    longest_close_run_end: u64,
    open_close_run: usize,

    shared_cell_ticks: Vec<u64>,
}

impl StackingWatch {
    fn sample(&mut self, sim: &Simulation, ids: &[u64], tick: u64) {
        if let Some((a, b, gap)) = stacking_min_gap(sim, ids) {
            self.series.push((tick, gap));
            if self.closest.is_none_or(|(_, _, best, _)| gap < best) {
                self.closest = Some((a, b, gap, tick));
            }
            if gap < VISIBLE_OVERLAP_LEPTONS {
                self.open_close_run += 1;
                if self.open_close_run > self.longest_close_run {
                    self.longest_close_run = self.open_close_run;
                    self.longest_close_run_end = tick;
                }
            } else {
                self.open_close_run = 0;
            }
        }
        if let Some((a, b, gap)) = stacking_min_gap_within_shared_cell(sim, ids)
            && self
                .closest_in_cell
                .is_none_or(|(_, _, best, _)| gap < best)
        {
            self.closest_in_cell = Some((a, b, gap, tick));
        }
        if !stacking_duplicates(&stacking_cells(sim, ids)).is_empty() {
            self.shared_cell_ticks.push(tick);
        }
    }

    fn report(&self, label: &str) {
        println!(
            "[{label}] samples={} closest(any pair)={:?} closest(shared cell)={:?} \
             longest run under {VISIBLE_OVERLAP_LEPTONS} leptons = {} tick(s) ending {} \
             shared-cell ticks = {}",
            self.series.len(),
            self.closest,
            self.closest_in_cell,
            self.longest_close_run,
            self.longest_close_run_end,
            self.shared_cell_ticks.len(),
        );
        let tightest: Vec<String> = {
            let mut s = self.series.clone();
            s.sort_by_key(|&(_, gap)| gap);
            s.iter()
                .take(12)
                .map(|(t, g)| format!("t{t}:{g}"))
                .collect()
        };
        println!("[{label}] tightest sampled ticks: {}", tightest.join(" "));
    }

    fn assert_no_reported_stacking(&self, label: &str) {
        let (a, b, gap, tick) = self
            .closest
            .unwrap_or_else(|| panic!("[{label}] measured no pair separation at all"));
        assert!(
            gap > REPORTED_HEADON_OVERLAP_LEPTONS,
            "[{label}] vehicles {a} and {b} closed to {gap} leptons ({:.2} cells) at tick {tick}; \
             the player's head-on report was {REPORTED_HEADON_OVERLAP_LEPTONS}",
            gap as f64 / 256.0
        );
        assert!(
            self.longest_close_run < SUSTAINED_OVERLAP_TICK_BOUND,
            "[{label}] some pair stayed inside {VISIBLE_OVERLAP_LEPTONS} leptons for {} \
             consecutive ticks (run ends at tick {}); the bound is \
             {SUSTAINED_OVERLAP_TICK_BOUND} and the passing build measures 0. For scale, \
             the player's group-move report was {REPORTED_SUSTAINED_OVERLAP_TICKS} \
             consecutive ticks and the known-bad intermediate build produced 28",
            self.longest_close_run,
            self.longest_close_run_end,
        );

        if let Some((ca, cb, cgap, ctick)) = self.closest_in_cell {
            let bound = derived_min_transit_separation_leptons();
            assert!(
                cgap >= bound,
                "[{label}] vehicles {ca} and {cb} shared a cell only {cgap} leptons \
                 ({:.2} cells) apart at tick {ctick}; retail's own admission rule cannot \
                 produce anything below {bound}",
                cgap as f64 / 256.0
            );
        }
    }
}

fn derived_min_transit_separation_leptons() -> i64 {
    use crate::sim::movement::drive_track::raw_track_points;
    let mut widest_first_step: i64 = 0;
    for raw_index in 1u8..16 {
        let points = raw_track_points(raw_index);
        if points.len() < 2 {
            continue;
        }
        let dx = i64::from(points[1].x) - i64::from(points[0].x);
        let dy = i64::from(points[1].y) - i64::from(points[0].y);
        let step = (((dx * dx + dy * dy) as f64).sqrt()) as i64;
        widest_first_step = widest_first_step.max(step);
    }
    256 - widest_first_step
}

#[test]
fn repro_second_vehicle_ordered_onto_an_occupied_cell() {

    let Some((mut sim, rules, grid)) = stacking_world(24) else {
        return;
    };

    let blocker = sim
        .spawn_object("MTNK", "Americans", 12, 8, 64, &rules)
        .expect("blocker spawns");
    let mover = sim
        .spawn_object("MTNK", "Americans", 6, 8, 64, &rules)
        .expect("mover spawns");

    let cmd = cmd_envelope(&sim, "Americans", 1, move_command(mover, (12, 8)));
    let _ = sim.advance_tick(&[cmd], Some(&rules), Some(&grid), None, 100);

    let mut shared_ticks: Vec<u64> = Vec::new();
    for tick in 0..400u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        let cells = stacking_cells(&sim, &[blocker, mover]);
        if !stacking_duplicates(&cells).is_empty() {
            shared_ticks.push(tick);
        }
    }

    println!("--- repro_second_vehicle_ordered_onto_an_occupied_cell ---");
    println!("blocker: {}", stacking_motion_state(&sim, blocker));
    println!("mover:   {}", stacking_motion_state(&sim, mover));
    println!("blocker cell: {}", stacking_cell_state(&sim, 12, 8));
    println!(
        "shared-cell ticks: count={} first={:?} last={:?}",
        shared_ticks.len(),
        shared_ticks.first(),
        shared_ticks.last()
    );

    let b = sim.substrate.entities.get(blocker).expect("blocker alive");
    let m = sim.substrate.entities.get(mover).expect("mover alive");
    assert_ne!(
        (b.position.rx(), b.position.ry()),
        (m.position.rx(), m.position.ry()),
        "two ground vehicles must never rest on the same cell"
    );

    assert!(
        shared_ticks.is_empty(),
        "two ground vehicles shared a cell during transit on ticks {shared_ticks:?}"
    );
}

#[test]
fn idle_objects_stay_out_of_the_touch_logs() {
    use crate::sim::entity_store::TouchReader;
    use crate::sim::touch_log::Touched;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=GAPOWR\n\
         [E1]\nStrength=125\nArmor=flak\nSpeed=4\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nStrength=300\n\
         Armor=heavy\nSpeed=6\nTurret=yes\n\
         [GAPOWR]\nStrength=750\nArmor=wood\nPower=100\n",
        ),
        &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("idle object rules parse");
    let (mut sim, rules, grid) = stacking_navigation_world(rules, 24);
    let mut vehicles = Vec::new();
    let mut infantry = Vec::new();
    let mut buildings = Vec::new();
    for x in 4..12u16 {
        for y in [6u16, 12] {
            vehicles.push(
                sim.spawn_object("MTNK", "Americans", x, y, 64, &rules)
                    .expect("tank spawns"),
            );
            infantry.push(
                sim.spawn_object("E1", "Americans", x, y + 3, 0, &rules)
                    .expect("infantry spawns"),
            );
        }
    }
    for x in [4u16, 7, 10] {
        buildings.push(
            sim.spawn_object("GAPOWR", "Americans", x, 19, 0, &rules)
                .expect("power plant spawns"),
        );
    }
    for _ in 0..3 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
    }
    let _ = sim
        .substrate
        .entities
        .take_touched(TouchReader::BlockerPlane);
    let mut ticks = BTreeMap::<u64, usize>::new();
    for _ in 0..40 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        let Touched::Ids(ids) = sim
            .substrate
            .entities
            .take_touched(TouchReader::BlockerPlane)
        else {
            panic!("an idle tick overflowed the touch log");
        };
        for id in ids.into_iter().collect::<BTreeSet<_>>() {
            *ticks.entry(id).or_default() += 1;
        }
    }
    let handed_out = |id: u64| ticks.get(&id).copied().unwrap_or(0);
    for &id in vehicles.iter().chain(&infantry) {
        assert!(handed_out(id) <= 3, "idle vehicle or infantry {id}");
    }
    for &id in &buildings {
        assert_eq!(handed_out(id), 0, "idle building {id}");
    }
}

type SharedCellsByTick = Vec<(u64, BTreeMap<(u16, u16), Vec<u64>>)>;

#[test]
#[ignore = "production Drive track: two tanks share a cell 186 leptons apart in transit"]
fn repro_group_move_of_eight_vehicles_to_one_cell() {
    let Some((mut sim, rules, grid)) = stacking_world(48) else {
        return;
    };

    let start_cells = [
        (6u16, 6u16),
        (7, 6),
        (8, 6),
        (9, 6),
        (6, 7),
        (7, 7),
        (8, 7),
        (9, 7),
    ];
    let ids = spawn_tanks(&mut sim, &rules, &start_cells);

    let target = (30u16, 30u16);
    let commands: Vec<CommandEnvelope> = ids
        .iter()
        .map(|&id| cmd_envelope(&sim, "Americans", 1, move_command(id, target)))
        .collect();

    let mut staged = commands.clone();
    adjust_staged_megamission_destinations(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut staged,
        &rules,
        None,
    );
    let assigned: Vec<(u64, (u16, u16))> = staged
        .iter()
        .filter_map(|c| match &c.payload {
            Command::Move {
                entity_id,
                target_rx,
                target_ry,
                ..
            } => Some((*entity_id, (*target_rx, *target_ry))),
            _ => None,
        })
        .collect();
    let mut assigned_counts: BTreeMap<(u16, u16), Vec<u64>> = BTreeMap::new();
    for &(id, cell) in &assigned {
        assigned_counts.entry(cell).or_default().push(id);
    }

    println!("--- repro_group_move_of_eight_vehicles_to_one_cell ---");
    println!("(a) distributor assignments (entity -> destination):");
    for (id, cell) in &assigned {
        println!("    {id} -> {cell:?}");
    }
    println!(
        "(a) distinct destinations = {} of {}; collisions = {:?}",
        assigned_counts.len(),
        assigned.len(),
        assigned_counts
            .iter()
            .filter(|(_, v)| v.len() > 1)
            .collect::<Vec<_>>()
    );

    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    let mut shared_by_tick: SharedCellsByTick = Vec::new();
    let mut shared_snapshots: Vec<String> = Vec::new();
    let mut watch = StackingWatch::default();
    for tick in 0..400u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        watch.sample(&sim, &ids, tick);
        let dups = stacking_duplicates(&stacking_cells(&sim, &ids));
        if !dups.is_empty() {
            for (cell, members) in &dups {
                shared_snapshots.push(format!(
                    "tick {tick} shared {cell:?} by {members:?}\n        grid: {}\n        {}",
                    stacking_cell_state(&sim, cell.0, cell.1),
                    members
                        .iter()
                        .map(|&id| stacking_motion_state(&sim, id))
                        .collect::<Vec<_>>()
                        .join("\n        "),
                ));
            }
            shared_by_tick.push((tick, dups));
        }
    }

    let final_cells = stacking_cells(&sim, &ids);
    println!("(b) final positions / (e) still-moving state:");
    for (id, _, _) in &final_cells {
        println!("    {}", stacking_motion_state(&sim, *id));
    }
    let final_dups = stacking_duplicates(&final_cells);
    println!("(b) cells shared AT REST: {final_dups:?}");

    let mut runs: Vec<(u64, u64)> = Vec::new();
    for &(tick, _) in &shared_by_tick {
        match runs.last_mut() {
            Some(last) if last.1 + 1 == tick => last.1 = tick,
            _ => runs.push((tick, tick)),
        }
    }
    println!(
        "(c) ticks with a shared cell: {} across {} consecutive run(s); \
         longest run = {} tick(s)",
        shared_by_tick.len(),
        runs.len(),
        runs.iter().map(|(a, b)| b - a + 1).max().unwrap_or(0),
    );
    println!("(c) runs (first..last tick): {runs:?}");

    println!("(d) grid + entity state at each sharing tick:");
    for snap in shared_snapshots.iter().take(8) {
        println!("    {snap}");
    }
    if shared_snapshots.len() > 8 {
        println!("    ... ({} more)", shared_snapshots.len() - 8);
    }

    assert!(
        final_dups.is_empty(),
        "ground vehicles must never rest on the same cell; shared: {final_dups:?}"
    );

    watch.report("group_move_eight_to_one_cell");
    watch.assert_no_reported_stacking("group_move_eight_to_one_cell");
}

#[test]
#[ignore = "production Drive track: two tanks share a cell 186 leptons apart in transit"]
fn repro_group_move_short_range_traces_every_tick() {
    let Some((mut sim, rules, grid)) = stacking_world(48) else {
        return;
    };

    let start_cells = [
        (10u16, 10u16),
        (11, 10),
        (12, 10),
        (13, 10),
        (10, 11),
        (11, 11),
        (12, 11),
        (13, 11),
    ];
    let ids = spawn_tanks(&mut sim, &rules, &start_cells);

    let target = (16u16, 16u16);
    let commands: Vec<CommandEnvelope> = ids
        .iter()
        .map(|&id| cmd_envelope(&sim, "Americans", 1, move_command(id, target)))
        .collect();

    let mut staged = commands.clone();
    adjust_staged_megamission_destinations(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut staged,
        &rules,
        None,
    );
    println!("--- repro_group_move_short_range_traces_every_tick ---");
    println!("(a) distributor assignments:");
    for c in &staged {
        if let Command::Move {
            entity_id,
            target_rx,
            target_ry,
            ..
        } = &c.payload
        {
            println!("    {entity_id} -> ({target_rx},{target_ry})");
        }
    }

    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    let mut shared_by_tick: SharedCellsByTick = Vec::new();
    let mut trace: Vec<String> = Vec::new();
    let mut watch = StackingWatch::default();
    for tick in 0..400u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        watch.sample(&sim, &ids, tick);
        let cells = stacking_cells(&sim, &ids);
        let dups = stacking_duplicates(&cells);
        if tick < 120 {
            trace.push(format!(
                "t{tick:>3} {}{}",
                cells
                    .iter()
                    .map(|(id, rx, ry)| format!("{id}:({rx},{ry})"))
                    .collect::<Vec<_>>()
                    .join(" "),
                if dups.is_empty() {
                    String::new()
                } else {
                    format!("   <<< SHARED {dups:?}")
                }
            ));
        }
        if !dups.is_empty() {
            for (cell, members) in &dups {
                trace.push(format!(
                    "t{tick:>3} SHARED {cell:?} by {members:?}\n        grid: {}\n        {}",
                    stacking_cell_state(&sim, cell.0, cell.1),
                    members
                        .iter()
                        .map(|&id| stacking_reservation_state(&sim, id))
                        .collect::<Vec<_>>()
                        .join("\n        "),
                ));
            }
            shared_by_tick.push((tick, dups));
        }
    }

    for line in &trace {
        println!("{line}");
    }

    let final_cells = stacking_cells(&sim, &ids);
    for (id, _, _) in &final_cells {
        println!("    {}", stacking_motion_state(&sim, *id));
    }
    let final_dups = stacking_duplicates(&final_cells);
    println!("cells shared AT REST: {final_dups:?}");
    println!("ticks with a shared cell: {}", shared_by_tick.len());

    assert!(
        final_dups.is_empty(),
        "ground vehicles must never rest on the same cell; shared: {final_dups:?}"
    );

    watch.report("group_move_short_range");
    watch.assert_no_reported_stacking("group_move_short_range");
}

fn stacking_cell_entry_verdict(
    sim: &Simulation,
    rules: &RuleSet,
    mover: u64,
    rx: u16,
    ry: u16,
) -> String {
    let Some(terrain) = sim.resolved_terrain.as_ref() else {
        return "<no terrain>".to_string();
    };
    let cell = terrain.native_cell_identity((rx as i16, ry as i16));
    let args = crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR;
    match foot_can_enter(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        mover,
        cell,
        args,
        rules,
    ) {
        Ok(code) => format!("code={code}"),
        Err(error) => format!("<{error}>"),
    }
}

#[test]
fn repro_two_moving_vehicles_pass_through_each_other() {
    let Some((mut sim, rules, grid)) = stacking_world(24) else {
        return;
    };

    let west = sim
        .spawn_object("MTNK", "Americans", 5, 10, 64, &rules)
        .expect("west tank spawns");
    let east = sim
        .spawn_object("MTNK", "Americans", 15, 10, 192, &rules)
        .expect("east tank spawns");

    let commands = vec![
        cmd_envelope(&sim, "Americans", 1, move_command(west, (16, 10))),
        cmd_envelope(&sim, "Americans", 1, move_command(east, (4, 10))),
    ];

    let mut staged = commands.clone();
    adjust_staged_megamission_destinations(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut staged,
        &rules,
        None,
    );
    println!("--- repro_two_moving_vehicles_pass_through_each_other ---");
    for c in &staged {
        if let Command::Move {
            entity_id,
            target_rx,
            target_ry,
            ..
        } = &c.payload
        {
            println!("    post-distributor: {entity_id} -> ({target_rx},{target_ry})");
        }
    }

    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    let ids = [west, east];
    let mut shared_ticks: Vec<u64> = Vec::new();
    let mut snapshots: Vec<String> = Vec::new();
    let mut closest_approach: Option<(i64, u64)> = None;
    let mut shared_cell_approach: Option<(u64, u64, i64, u64)> = None;

    let path_of = |sim: &Simulation, id| {
        sim.substrate
            .entities
            .get(id)
            .filter(|e| crate::sim::movement::motion_query::is_moving(&e) == Some(true))
            .map(|e| e.navigation.path_replay().route_cells())
            .unwrap_or_default()
    };
    let mut previous_paths = [path_of(&sim, west), path_of(&sim, east)];
    let mut route_trace = vec![format!(
        "initial west={:?} east={:?}",
        previous_paths[0], previous_paths[1]
    )];
    for tick in 0..400u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        for (index, id) in ids.iter().copied().enumerate() {
            let path = path_of(&sim, id);
            if path != previous_paths[index] {
                route_trace.push(format!(
                    "tick {tick} receiver {id} path {path:?}; {}",
                    stacking_motion_state(&sim, id)
                ));
                previous_paths[index] = path;
            }
        }
        if let Some(gap) = stacking_gap(&sim, west, east)
            && closest_approach.is_none_or(|(best, _)| gap < best)
        {
            closest_approach = Some((gap, tick));
        }
        if let Some((a, b, gap)) = stacking_min_gap_within_shared_cell(&sim, &ids)
            && shared_cell_approach.is_none_or(|(_, _, best, _)| gap < best)
        {
            shared_cell_approach = Some((a, b, gap, tick));
        }
        let dups = stacking_duplicates(&stacking_cells(&sim, &ids));
        if !dups.is_empty() {
            shared_ticks.push(tick);
            for (cell, members) in &dups {
                snapshots.push(format!(
                    "tick {tick} cell {cell:?} members {members:?}\n        grid: {}\n        {}\n        \
                     cell-entry predicate for {}: {}",
                    stacking_cell_state(&sim, cell.0, cell.1),
                    members
                        .iter()
                        .map(|&id| stacking_motion_state(&sim, id))
                        .collect::<Vec<_>>()
                        .join("\n        "),
                    members[1],
                    stacking_cell_entry_verdict(&sim, &rules, members[1], cell.0, cell.1),
                ));
            }
        }
    }

    for row in &route_trace {
        println!("    route: {row}");
    }
    println!("west: {}", stacking_motion_state(&sim, west));
    println!("east: {}", stacking_motion_state(&sim, east));
    println!("shared ticks: {} -> {shared_ticks:?}", shared_ticks.len());
    for snap in snapshots.iter().take(10) {
        println!("    {snap}");
    }
    if snapshots.len() > 10 {
        println!("    ... ({} more)", snapshots.len() - 10);
    }

    const VISIBLE_OVERLAP_LEPTONS: i64 = 108;

    const SHARED_CELL_FLOOR_LEPTONS: i64 = 116;
    const SHARED_CELL_TICKS: usize = 1;
    let bound = derived_min_transit_separation_leptons();
    let (gap, gap_tick) = closest_approach.expect("both movers sampled");
    println!(
        "closest approach (any pair): {gap} leptons ({:.2} cells) at tick {gap_tick}; \
         transit bound {bound}, visible-overlap floor {VISIBLE_OVERLAP_LEPTONS}; \
         closest approach while sharing a cell: {shared_cell_approach:?}",
        gap as f64 / 256.0
    );
    assert!(
        gap >= VISIBLE_OVERLAP_LEPTONS,
        "head-on pair closed to {gap} leptons ({:.2} cells) at tick {gap_tick} — hulls visibly overlap",
        gap as f64 / 256.0
    );
    if let Some((a, b, shared_gap, shared_tick)) = shared_cell_approach {
        assert!(
            shared_gap >= SHARED_CELL_FLOOR_LEPTONS,
            "vehicles {a} and {b} shared a cell only {shared_gap} leptons ({:.2} cells) at tick {shared_tick}",
            shared_gap as f64 / 256.0
        );
    }

    assert!(
        shared_ticks.len() <= SHARED_CELL_TICKS,
        "two moving ground vehicles shared a cell on ticks {shared_ticks:?}"
    );
}

fn stacking_reservation_state(sim: &Simulation, id: u64) -> String {
    let Some(e) = sim.substrate.entities.get(id) else {
        return format!("{id}:<gone>");
    };
    let Some(d) = retained_drive(e) else {
        return format!("{id}:<no drive>");
    };
    format!(
        "{id}@({},{})sub({},{}) head_to={:?} cur_cleared={}",
        e.position.rx(),
        e.position.ry(),
        e.position.sub_x(),
        e.position.sub_y(),
        d.head_to()
            .map(|head| ((head.x / 256) as u16, (head.y / 256) as u16)),
        !e.foot_occupation_enabled(),
    )
}

#[test]
fn repro_two_moving_vehicles_reservation_trace() {
    let Some((mut sim, rules, grid)) = stacking_world(24) else {
        return;
    };

    let west = sim
        .spawn_object("MTNK", "Americans", 5, 10, 64, &rules)
        .expect("west tank spawns");
    let east = sim
        .spawn_object("MTNK", "Americans", 15, 10, 192, &rules)
        .expect("east tank spawns");

    let commands = vec![
        cmd_envelope(&sim, "Americans", 1, move_command(west, (16, 10))),
        cmd_envelope(&sim, "Americans", 1, move_command(east, (4, 10))),
    ];
    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    println!("--- repro_two_moving_vehicles_reservation_trace ---");

    let mut double_reservation_ticks: Vec<(u64, (u16, u16))> = Vec::new();
    for tick in 0..80u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        let heads: Vec<Option<(u16, u16)>> = [west, east]
            .iter()
            .map(|&id| {
                sim.substrate
                    .entities
                    .get(id)
                    .and_then(retained_drive)
                    .and_then(|d| d.head_to())
                    .map(|head| ((head.x / 256) as u16, (head.y / 256) as u16))
            })
            .collect();
        if let (Some(a), Some(b)) = (heads[0], heads[1])
            && a == b
        {
            double_reservation_ticks.push((tick, a));
        }
        if !(40..=75).contains(&tick) {
            continue;
        }
        let bits: Vec<String> = (9u16..=11)
            .map(|rx| {
                format!(
                    "({rx},10)=0x{:02X}/n{}",
                    sim.substrate.raw_cell_occupation.ground_bits(rx, 10),
                    sim.substrate
                        .occupancy
                        .count_on_layer(rx, 10, MovementLayer::Ground),
                )
            })
            .collect();
        println!(
            "t{tick:>3} | {} | {} | cells {}",
            stacking_reservation_state(&sim, west),
            stacking_reservation_state(&sim, east),
            bits.join(" "),
        );
    }

    println!("double-reserved ticks: {double_reservation_ticks:?}");

    let west_moved = sim
        .substrate
        .entities
        .get(west)
        .is_some_and(|e| (e.position.rx(), e.position.ry()) != (5, 10));
    let east_moved = sim
        .substrate
        .entities
        .get(east)
        .is_some_and(|e| (e.position.rx(), e.position.ry()) != (15, 10));
    assert!(
        west_moved && east_moved,
        "the reservation check is vacuous unless both movers actually moved;          west_moved={west_moved} east_moved={east_moved} — {} | {}",
        stacking_motion_state(&sim, west),
        stacking_motion_state(&sim, east)
    );
    assert!(
        double_reservation_ticks.is_empty(),
        "two Drive movers held the head-to cell reservation on the SAME cell: \
         {double_reservation_ticks:?}"
    );
}

#[test]
#[ignore = "production Drive path drops both head-on orders (JIM on retail Dustbowl too)"]
fn head_on_pair_resolves_without_deadlock() {
    let Some((mut sim, rules, grid)) = stacking_world(24) else {
        return;
    };

    let west = sim
        .spawn_object("MTNK", "Americans", 5, 10, 64, &rules)
        .expect("west tank spawns");
    let east = sim
        .spawn_object("MTNK", "Americans", 15, 10, 192, &rules)
        .expect("east tank spawns");

    let commands = vec![
        cmd_envelope(&sim, "Americans", 1, move_command(west, (16, 10))),
        cmd_envelope(&sim, "Americans", 1, move_command(east, (4, 10))),
    ];
    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    let mut west_done_at: Option<u64> = None;
    let mut east_done_at: Option<u64> = None;
    for tick in 0..900u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        let w = sim.substrate.entities.get(west).expect("west alive");
        let e = sim.substrate.entities.get(east).expect("east alive");
        if west_done_at.is_none() && (w.position.rx(), w.position.ry()) == (16, 10) {
            west_done_at = Some(tick);
        }
        if east_done_at.is_none() && (e.position.rx(), e.position.ry()) == (4, 10) {
            east_done_at = Some(tick);
        }
        if west_done_at.is_some() && east_done_at.is_some() {
            break;
        }
    }

    println!("--- head_on_pair_resolves_without_deadlock ---");
    println!("west: {}", stacking_motion_state(&sim, west));
    println!("east: {}", stacking_motion_state(&sim, east));
    println!("west reached goal at tick {west_done_at:?}, east at {east_done_at:?}");

    assert!(
        west_done_at.is_some(),
        "west tank never reached (16,10): {}",
        stacking_motion_state(&sim, west)
    );
    assert!(
        east_done_at.is_some(),
        "east tank never reached (4,10): {}",
        stacking_motion_state(&sim, east)
    );
}

#[test]
fn column_of_vehicles_all_arrive_without_stacking() {
    let Some((mut sim, rules, grid)) = stacking_world(32) else {
        return;
    };

    let starts = [(5u16, 10u16), (6, 10), (7, 10), (8, 10)];
    let goals = [(18u16, 10u16), (19, 10), (20, 10), (21, 10)];
    let ids = spawn_tanks(&mut sim, &rules, &starts);

    let commands: Vec<CommandEnvelope> = ids
        .iter()
        .zip(goals.iter())
        .map(|(&id, &goal)| cmd_envelope(&sim, "Americans", 1, move_command(id, goal)))
        .collect();
    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    let mut watch = StackingWatch::default();
    for tick in 0..900u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        watch.sample(&sim, &ids, tick);
    }

    println!("--- column_of_vehicles_all_arrive_without_stacking ---");
    for &id in &ids {
        println!("    {}", stacking_motion_state(&sim, id));
    }

    let mut stalled: Vec<String> = Vec::new();
    for (&id, &goal) in ids.iter().zip(goals.iter()) {
        let at_goal = sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|e| (e.position.rx(), e.position.ry()) == goal);
        if !at_goal {
            stalled.push(format!(
                "{} (wanted {goal:?})",
                stacking_motion_state(&sim, id)
            ));
        }
    }

    assert!(
        stalled.is_empty(),
        "column members never reached their destinations: {stalled:?}"
    );

    watch.report("column_of_four");
    watch.assert_no_reported_stacking("column_of_four");
}

#[test]
fn group_move_never_draws_two_hulls_on_one_spot() {
    let Some((mut sim, rules, grid)) = stacking_world(48) else {
        return;
    };

    let start_cells = [
        (10u16, 10u16),
        (11, 10),
        (12, 10),
        (13, 10),
        (10, 11),
        (11, 11),
        (12, 11),
        (13, 11),
    ];
    let ids = spawn_tanks(&mut sim, &rules, &start_cells);
    let commands: Vec<CommandEnvelope> = ids
        .iter()
        .map(|&id| cmd_envelope(&sim, "Americans", 1, move_command(id, (16, 16))))
        .collect();
    let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 100);

    let mut worst: Option<(u64, u64, u64, i64)> = None;
    for tick in 0..400u64 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        if let Some((a, b, gap)) = stacking_min_gap(&sim, &ids)
            && worst.is_none_or(|(_, _, _, best)| gap < best)
        {
            worst = Some((tick, a, b, gap));
        }
    }

    let (tick, a, b, gap) = worst.expect("at least one pair sampled");
    println!(
        "--- group_move_never_draws_two_hulls_on_one_spot ---\n\
         closest approach: {gap} leptons ({:.2} cells) between {a} and {b} at tick {tick}",
        gap as f64 / 256.0
    );

    assert!(
        gap >= 128,
        "two vehicles closed to {gap} leptons ({:.2} cells) at tick {tick} \
         ({a} and {b}) — hulls visibly overlap",
        gap as f64 / 256.0
    );
}

fn group_spread(sim: &Simulation, rules: &RuleSet, ids: &[u64]) -> Vec<(u16, u16)> {
    let mut staged = ids
        .iter()
        .map(|&id| cmd_envelope(sim, "Americans", 1, move_command(id, (20, 20))))
        .collect::<Vec<_>>();
    adjust_staged_megamission_destinations(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut staged,
        rules,
        None,
    );
    staged
        .iter()
        .map(|command| match command.payload {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => (target_rx, target_ry),
            _ => unreachable!("the run holds Move orders"),
        })
        .collect()
}

#[test]
fn a_group_spread_asks_each_members_can_enter_cell_at_the_target_height() {
    use crate::sim::movement::fresh_oracle_seam::{self, FreshCallRecord};
    let Some((mut sim, rules, _)) = stacking_world(32) else {
        return;
    };
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(20, 20)
        .unwrap()
        .level = 2;
    let west = sim
        .spawn_object("MTNK", "Americans", 6, 6, 64, &rules)
        .expect("tank spawns");
    let east = sim
        .spawn_object("MTNK", "Americans", 8, 6, 64, &rules)
        .expect("tank spawns");

    fresh_oracle_seam::install(vec![7, 0], Vec::new());
    let targets = group_spread(&sim, &rules, &[west, east]);
    let (records, unused) = fresh_oracle_seam::finish();

    let asked = |cell, code| FreshCallRecord::CanEnter {
        cell,
        direction: -1,
        height: 2,
        code,
    };
    assert_eq!(records, [asked((19, 20), 7), asked((18, 20), 0)]);
    assert_eq!(unused, 0);
    assert_eq!(targets, [(20, 20), (20, 20)]);
}

#[test]
fn a_group_spread_keeps_aircraft_out_of_shrouded_cells() {
    for revealed in [false, true] {
        let Some((mut sim, rules, _)) = stacking_world(32) else {
            return;
        };
        let west = sim
            .spawn_object("ORCA", "Americans", 6, 6, 64, &rules)
            .expect("Harrier spawns");
        let east = sim
            .spawn_object("ORCA", "Americans", 8, 6, 64, &rules)
            .expect("Harrier spawns");
        for id in [west, east] {
            let harrier = sim.substrate.entities.get_mut(id).unwrap();
            harrier
                .seldom
                .discovery
                .set_owned_by_current_house_for_test(true);
        }
        let owner = sim.interner.intern("Americans");
        *sim.fog = crate::sim::vision::FogState::new(32, 32);
        if revealed {
            crate::sim::vision::reveal_radius(&mut sim.fog, owner, 20, 20, 8);
            assert!(sim.fog.is_ground_unshrouded(owner, 19, 20));
        }

        let targets = group_spread(&sim, &rules, &[west, east]);

        let western = if revealed { (19, 20) } else { (20, 20) };
        assert_eq!(targets, [western, (20, 20)], "revealed {revealed}");
    }
}

#[test]
fn a_group_spread_asks_infantry_with_a_flagged_targets_deck_height() {
    use crate::sim::movement::fresh_oracle_seam::{self, FreshCallRecord};
    let Some((mut sim, rules, _)) = stacking_world(32) else {
        return;
    };
    let target = sim
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(20, 20)
        .unwrap();
    target.level = 1;
    target.bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    let west = sim
        .spawn_object("E1", "Americans", 6, 6, 0, &rules)
        .expect("infantry spawns");
    let east = sim
        .spawn_object("E1", "Americans", 8, 6, 0, &rules)
        .expect("infantry spawns");

    fresh_oracle_seam::install(vec![0; 6], Vec::new());
    let targets = group_spread(&sim, &rules, &[west, east]);
    let (records, unused) = fresh_oracle_seam::finish();

    assert_eq!(unused, 0, "six probes, one Can_Enter_Cell each");
    for record in &records {
        let FreshCallRecord::CanEnter {
            cell,
            direction,
            height,
            ..
        } = record
        else {
            panic!("unexpected call {record:?}");
        };
        assert_eq!((cell.1, *direction, *height), (20, -1, 5), "{record:?}");
    }
    assert_eq!(targets, [(20, 20), (20, 20)]);
}
