use super::lifecycle_tests::common_raw_terrain_cell;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::crew_survival::DyingTransport;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::track_process::TrackFamily;
use crate::sim::occupancy::RawCellKey;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::passenger::PassengerRole;
use crate::sim::pathfinding::{PathGrid, zone_map::ZoneGrid};
use crate::sim::rng::SimRng;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::{FrameEffects, Simulation};
use serde_json::{Value, json};
use std::sync::Arc;

const RULES: &str = "[VehicleTypes]\n0=APC\n1=MTNK\n\
    [APC]\nStrength=300\nPassengers=12\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [MTNK]\nStrength=300\nSight=8\nCrusher=yes\nROT=5\nSpeed=7\n\
    SpeedType=Track\nMovementZone=Normal\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=100%\n\
    Amphibious=100%\nFloatBeach=100%\nHover=100%\nBuildable=yes\n";

fn cell(value: &Value) -> (u16, u16) {
    (
        value[0].as_u64().unwrap() as u16,
        value[1].as_u64().unwrap() as u16,
    )
}

fn world(rules: &RuleSet) -> Simulation {
    let costs = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    let mut terrain = ResolvedTerrainGrid::from_cells(
        32,
        32,
        (0..32)
            .flat_map(|y| {
                (0..32).map(move |x| {
                    let mut cell = common_raw_terrain_cell(x, y, 0, false);
                    cell.speed_costs = costs;
                    cell.base_speed_costs = costs;
                    cell
                })
            })
            .collect(),
    );
    crate::map::resolved_terrain::install_ordinary_repair_test_catalog(&mut terrain);
    let bounds =
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(16, 0, 0, 32, 32);
    let bridges =
        BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 300, (16, 16));
    let path = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_native_map_context(
        &path,
        &terrain,
        bridges.endpoint_records(),
        Some((16, 16)),
        Some(bounds),
    );
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    *sim.playfield_bounds = Some(bounds);
    *sim.playfield_size_height = Some(16);
    sim.session.set_map_width_for_test(32);
    sim.session.set_map_height_for_test(32);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session.publish_started();
    *sim.overlay_grid = Some(OverlayGrid::new(32, 32));
    *sim.bridge_state = Some(bridges);
    *sim.zone_grid = Some(zones.into());
    *sim.path_grid = Some(Arc::new(path));
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        terrain,
    );
    let owner = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(owner), true, 0, 10);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    sim.session.set_current_house_for_test(Some(owner));
    sim
}

fn state(sim: &Simulation, id: u64) -> Value {
    let entity = sim.substrate.entities.get(id).unwrap();
    let position = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let nav = entity.navigation.nav_com().map(|nav| match nav {
        NavTargetRef::Cell { rx, ry } => [rx, ry],
        NavTargetRef::Object { .. } => panic!("unexpected object NavCom"),
    });

    let destination = entity
        .locomotor
        .as_ref()
        .unwrap()
        .track_destination(TrackFamily::Drive)
        .map_or([0, 0, 0], |coord| [coord.x, coord.y, coord.z]);
    json!({
        "alive": entity.lifecycle.object_alive(),
        "limbo": entity.lifecycle.in_limbo(),
        "marked": entity.lifecycle.cell_marked(),
        "logic_registered": sim.live_object_order_snapshot().contains(&id),
        "position": [position.x, position.y, position.z],
        "mission": entity.mission.current().raw(),
        "queued": entity.mission.queued().raw(),
        "mega_mission": if entity.seldom.mega_mission.is_attack_move() { 29 } else { -1 },
        "transporter": entity.passenger_role().transporter().is_some(),
        "nav_cell": nav,
        "drive_destination": destination,
    })
}
