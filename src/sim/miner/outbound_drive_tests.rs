use crate::sim::movement::locomotion::piggyback::StashedLocomotor;

use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::house_state::HouseState;
use crate::sim::miner::{CargoBale, MinerKind, MinerState, ResourceType};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::current_speed_for_test;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::passability::LandType;
use crate::sim::pathfinding::zone_hierarchy::{
    ZoneEdgeRecord, ZoneHierarchy, ZoneLevelGraph, ZoneRecord,
};
use crate::sim::rng::SimRngLogicalState;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::rebuild_zone_grid;
use crate::sim::world::rng_state;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use crate::util::fixed_math::{SIM_ZERO, SimFixed};

const GRID_SIZE: u16 = 64;
const START: (u16, u16) = (32, 32);

const RATE_EPILOGUE_JITTER_MAX: u32 = 2;

struct OutboundContractOracle {
    rules: RuleSet,
    overlays: OverlayTypeRegistry,
    tib01: u8,
    clear_speed_costs: SpeedCostProfile,
    tiberium_speed_costs: SpeedCostProfile,
}

fn production_sim(seed: u64, oracle: &OutboundContractOracle) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    intern_rule_type_ids(&mut sim.interner, &oracle.rules);
    sim.resolve_type_handles(&oracle.rules);
    sim
}

fn seed_human_house(sim: &mut Simulation, owner: &str) {
    let owner_id = sim.interner.intern(owner);
    sim.houses.register(HouseState::new(
        owner_id,
        0,
        Some(owner_id),
        true,
        crate::sim::production::STARTING_CREDITS,
        10,
    ));
}

fn resolved_cell(
    rx: u16,
    ry: u16,
    land_type: u8,
    speed_costs: SpeedCostProfile,
) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        land_type,
        speed_costs,
        zone_type: zone_class::GROUND,
        base_land_type: LandType::Clear.as_index(),
        base_speed_costs: speed_costs,
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

fn staged_terrain(
    oracle: &OutboundContractOracle,
    ore_cells: &[(u16, u16)],
) -> ResolvedTerrainGrid {
    let clear_land_type = LandType::Clear.as_index();
    let mut terrain = ResolvedTerrainGrid::from_cells(
        GRID_SIZE,
        GRID_SIZE,
        (0..GRID_SIZE)
            .flat_map(|ry| {
                (0..GRID_SIZE)
                    .map(move |rx| resolved_cell(rx, ry, clear_land_type, oracle.clear_speed_costs))
            })
            .collect(),
    );
    for &(rx, ry) in ore_cells {
        let cell = terrain.cell_mut_for_test(rx, ry).expect("staged ore cell");
        let tiberium_land_type = LandType::Tiberium.as_index();
        cell.land_type = tiberium_land_type;
        cell.speed_costs = oracle.tiberium_speed_costs;
        cell.allows_tiberium = true;
    }
    terrain
}

fn install_world(
    sim: &mut Simulation,
    oracle: &OutboundContractOracle,
    grid: &PathGrid,
    ore_cells: &[(u16, u16)],
    install_zones: bool,
) {
    let terrain = staged_terrain(oracle, ore_cells);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -64,
        off_100: -1,
        off_104: 128,
        off_108: 65,
    }));

    sim.set_playfield_size_height_for_test(Some(i32::from(terrain.height())));
    *sim.resolved_terrain = Some(terrain);
    *sim.overlay_grid = Some(OverlayGrid::new(GRID_SIZE, GRID_SIZE));
    for &(rx, ry) in ore_cells {
        sim.overlay_grid
            .as_mut()
            .expect("overlay grid")
            .place_overlay(rx, ry, oracle.tib01, 0);
    }

    *sim.path_grid = Some(std::sync::Arc::new(grid.clone()));
    if install_zones {
        rebuild_zone_grid(
            sim.playfield_bounds(),
            &mut sim.zone_grid,
            &mut sim.path_grid,
            sim.resolved_terrain.as_ref(),
            sim.bridge_state.as_ref(),
            sim.overlay_grid.as_ref(),
            grid,
        );
        assert!(sim.zone_grid.is_some());
    } else {
        *sim.zone_grid = None;
    }
    for &(rx, ry) in ore_cells {
        let cell = sim.resolved_terrain.as_ref().unwrap().cell(rx, ry).unwrap();
        assert_eq!(
            cell.speed_costs.cost_for_speed_type(SpeedType::Track),
            Some(crate::rules::terrain_rules::test_speed_percent(70))
        );
    }
}

fn rock_where_grid_blocks(sim: &mut Simulation, grid: &PathGrid) {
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
    for ry in 0..GRID_SIZE {
        for rx in 0..GRID_SIZE {
            if grid.is_walkable(rx, ry)
                || sim
                    .substrate
                    .occupancy
                    .first_building_on_layer(rx, ry, MovementLayer::Ground)
                    .is_some()
            {
                continue;
            }
            let cell = sim
                .resolved_terrain
                .as_mut()
                .and_then(|terrain| terrain.cell_mut_for_test(rx, ry))
                .expect("staged cell");
            cell.land_type = LandType::Rock.as_index();
            cell.speed_costs = rock;
            cell.zone_type = zone_class::IMPASSABLE;
            cell.base_land_type = LandType::Rock.as_index();
            cell.base_speed_costs = rock;
        }
    }
}

fn spawn_stock_miner(
    sim: &mut Simulation,
    oracle: &OutboundContractOracle,
    type_id: &str,
    expected_kind: MinerKind,
) -> u64 {
    let id = sim
        .spawn_object(type_id, "Americans", START.0, START.1, 0, &oracle.rules)
        .unwrap_or_else(|| panic!("spawn {type_id}"));
    let entity = sim.substrate.entities.get(id).expect("spawned miner");
    assert!(entity.lifecycle.object_alive());
    assert!(!entity.lifecycle.in_limbo());
    assert!(entity.lifecycle.cell_marked());
    assert!(entity.seldom.in_logic_vector.is_member());
    assert!(sim.live_object_order_snapshot().contains(&id));
    assert_eq!(entity.miner().expect("miner component").kind, expected_kind,);
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .expect("stock locomotor")
            .movement_zone(),
        MovementZone::Crusher,
    );
    id
}

fn spawn_inert_dock_instance(sim: &mut Simulation) {
    const INERT_DOCK_ID: u64 = 900;
    let owner_id = sim.interner.intern("Americans");
    let type_id = sim.interner.intern("GAREFN");
    let mut ge = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        INERT_DOCK_ID,
        1,
        1,
        0,
        0,
        owner_id,
        crate::sim::combat::Health::new(900),
        type_id,
        crate::map::entities::EntityCategory::Structure,
        0,
        5,
        false,
    );
    ge.lifecycle.set_in_limbo_for_test(false);
    sim.substrate.entities.insert(ge);

    if !sim.houses.contains_key(&owner_id) {
        seed_human_house(sim, "Americans");
    }
    crate::sim::house_tracking::HouseTracking::register_object(
        &mut sim.substrate,
        &mut sim.houses,
        INERT_DOCK_ID,
    );
    if sim.next_stable_object_id() <= INERT_DOCK_ID {
        set_next_stable_object_id_for_test(
            &mut sim.substrate.next_stable_object_id,
            INERT_DOCK_ID + 1,
        );
    }
}

fn spawn_stock_refinery(
    sim: &mut Simulation,
    oracle: &OutboundContractOracle,
    anchor: (u16, u16),
) -> u64 {

    if sim
        .interner
        .get("Americans")
        .is_none_or(|owner| !sim.houses.contains_key(&owner))
    {
        seed_human_house(sim, "Americans");
    }
    let id = sim
        .spawn_object("GAREFN", "Americans", anchor.0, anchor.1, 0, &oracle.rules)
        .expect("spawn GAREFN");
    let entity = sim.substrate.entities.get(id).expect("spawned refinery");
    assert!(entity.lifecycle.object_alive());
    assert!(!entity.lifecycle.in_limbo());
    assert!(entity.lifecycle.cell_marked());
    assert!(entity.seldom.in_logic_vector.is_member());
    assert!(sim.live_object_order_snapshot().contains(&id));
    id
}

fn arm_full_ore_return(sim: &mut Simulation, entity_id: u64, rules: &RuleSet) {
    sim.substrate.update_miner(entity_id, |miner| {
        miner.cargo = (0..miner.capacity_bales)
            .map(|_| {
                CargoBale::of_type(
                    crate::rules::tiberium_type::TiberiumTypeId(0),
                    ResourceType::Ore,
                    rules,
                )
                .expect("rules list the first Tiberium type")
            })
            .collect();
    });
    let entity = sim
        .substrate
        .entities
        .get_mut(entity_id)
        .expect("miner entity");
    entity
        .mission
        .set_handler_state(MinerState::ReturnToRefinery.cursor());
}

fn arm_search(sim: &mut Simulation, entity_id: u64) {
    let entity = sim
        .substrate
        .entities
        .get_mut(entity_id)
        .expect("miner entity");
    entity
        .mission
        .set_handler_state(MinerState::SearchOre.cursor());
    entity.restart_native_stage(0, 0, 0);
}

fn advance(sim: &mut Simulation, oracle: &OutboundContractOracle, grid: &PathGrid) {
    let _ = sim.advance_tick(
        &[],
        Some(&oracle.rules),
        Some(grid),
        Some(&oracle.overlays),
        67,
    );
}

fn position_tuple(sim: &Simulation, entity_id: u64) -> (u16, u16, SimFixed, SimFixed) {
    let position = &sim
        .substrate
        .entities
        .get(entity_id)
        .expect("entity")
        .position;
    (
        position.rx(),
        position.ry(),
        position.sub_x(),
        position.sub_y(),
    )
}

fn assert_ore_intact(sim: &Simulation, oracle: &OutboundContractOracle, target: (u16, u16)) {
    let overlay = sim
        .overlay_grid
        .as_ref()
        .expect("overlay grid")
        .cell(target.0, target.1);
    assert_eq!(overlay.overlay_id, Some(oracle.tib01));
    assert_eq!(overlay.overlay_data, 0);
}

fn assert_command_state(sim: &Simulation, entity_id: u64, target: (u16, u16)) {
    let entity = sim.substrate.entities.get(entity_id).expect("miner entity");

    let route = entity.navigation.path_replay().installed_cells(START);
    assert_eq!(route.first().copied(), Some(START));
    assert_eq!(route.last().copied(), Some(target));
    assert_eq!(
        crate::sim::movement::movement_goal_cell(entity),
        Some(target)
    );
    assert_eq!(
        entity.navigation.nav_com(),
        Some(NavTargetRef::cell(target.0, target.1)),
    );
    let expected_coord = DriveCoord::cell(target.0, target.1, 0);
    let drive = entity
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .expect("Drive runtime");
    assert_eq!(drive.destination(), Some(expected_coord));

    let expected_head = DriveCoord::cell(START.0, START.1 - 1, 0);
    assert_eq!(drive.head_to(), Some(expected_head));
    assert_eq!(
        drive.track().turn_index(),
        0,
        "accepted northbound straight track"
    );
    assert!(drive.track().cursor() >= 0);
    assert!(!drive.track().reversed());
    assert!(!entity.navigation.path_replay().directions().is_empty());

    assert!(entity.foot_speed.applied_fraction() > SIM_ZERO);
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .expect("active locomotor")
            .active_kind(),
        LocomotorKind::Drive,
    );
}

fn locomotor_tuple(
    sim: &Simulation,
    entity_id: u64,
) -> (
    LocomotorKind,
    LocomotorKind,
    Option<StashedLocomotor>,
    MovementLayer,
) {
    let locomotor = sim
        .substrate
        .entities
        .get(entity_id)
        .and_then(|entity| entity.locomotor.as_ref())
        .expect("locomotor");
    (
        locomotor.active_kind(),
        locomotor.effective_kind(),
        locomotor.piggyback().clone(),
        locomotor.layer(),
    )
}

fn scenario_after_one_epilogue_draw(sim: &mut Simulation) -> SimRngLogicalState {
    let mut probe = sim.scenario_rng.clone();
    let _ = probe.next_range_u32_inclusive(0, RATE_EPILOGUE_JITTER_MAX);
    probe.logical_state()
}

fn arm_dispatch_now(sim: &mut Simulation, entity_id: u64) {
    let now = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .get_mut(entity_id)
        .expect("miner entity")
        .mission
        .write_dispatch_epilogue(now, 0);
}

fn get_capacity(sim: &Simulation, entity_id: u64) -> u16 {
    sim.substrate
        .entities
        .get(entity_id)
        .and_then(|entity| entity.miner())
        .expect("miner")
        .capacity_bales
}

fn assert_contract_section(contract: &IniFile, retail: &IniFile, section_name: &str) {
    let contract_section = contract
        .section(section_name)
        .unwrap_or_else(|| panic!("contract section [{section_name}]"));
    let retail_section = retail
        .section(section_name)
        .unwrap_or_else(|| panic!("retail section [{section_name}]"));
    for key in contract_section.keys() {
        assert_eq!(
            retail_section.get_for_test(key),
            contract_section.get_for_test(key),
            "retail [{section_name}] {key}= must match the tracked contract"
        );
    }
}

fn assert_miner_object_contract(contract: &RuleSet, retail: &RuleSet, id: &str) {
    let expected = contract
        .object(id)
        .unwrap_or_else(|| panic!("contract {id}"));
    let actual = retail.object(id).unwrap_or_else(|| panic!("retail {id}"));

    assert_eq!(actual.strength, expected.strength, "{id} Strength");
    assert_eq!(actual.armor, expected.armor, "{id} Armor");
    assert_eq!(actual.harvester, expected.harvester, "{id} Harvester");
    assert_eq!(actual.speed, expected.speed, "{id} Speed");
    assert_eq!(actual.storage, expected.storage, "{id} Storage");
    assert_eq!(actual.turret_rot, expected.turret_rot, "{id} ROT");
    assert_eq!(actual.crusher, expected.crusher, "{id} Crusher");
    assert_eq!(actual.locomotor, expected.locomotor, "{id} Locomotor");
    assert_eq!(
        actual.movement_zone, expected.movement_zone,
        "{id} MovementZone"
    );
    assert_eq!(actual.speed_type, expected.speed_type, "{id} SpeedType");
    assert_eq!(actual.teleporter, expected.teleporter, "{id} Teleporter");
    assert_eq!(actual.accelerates, expected.accelerates, "{id} Accelerates");
    assert_eq!(
        actual.accel_factor, expected.accel_factor,
        "{id} acceleration double"
    );
    assert_eq!(
        actual.decel_factor, expected.decel_factor,
        "{id} deceleration double"
    );
    assert_eq!(
        actual.slowdown_distance, expected.slowdown_distance,
        "{id} slowdown distance"
    );
    assert_eq!(actual.dock, expected.dock, "{id} Dock");
}
