use crate::sim::movement::DriveLocomotionRuntime;
use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::greatest_threat::{
    HOUSE_SELECTS_OWN_COEFFICIENTS, ThreatCoefficients, ThreatReference, calculate_threat_score,
};
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::infantry::InfantryRuntime;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionTimer};
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::occupancy::CellListInsertion;
use crate::sim::rng::SimRng;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::infantry_death::begin_infantry_death_sequence;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_map_services::map_size_diamond;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::techno_ai::target_scan::greatest_threat_represented;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::MaskedX87Chop53;

#[path = "area_guard_oracle_tests.rs"]
mod area_guard_oracle_tests;

pub(in crate::sim::world::techno_ai) fn signed(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

pub(in crate::sim::world::techno_ai) fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|index| signed(&value[index]))
}

fn hex_double(value: f64) -> String {
    value
        .to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn rules_receipt(rules: &RuleSet) -> Value {
    json!({
        "guard_mode_stray": rules.general.guard_mode_stray,
        "idle_action_frequency_bits": hex_double(rules.general.idle_action_frequency),
    })
}

fn sections_ini(sections: &Value) -> IniFile {
    let mut text = String::new();
    for (section, entries) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in entries.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

pub(super) fn assert_rng(sim: &Simulation, expected: &Value, name: &str) {
    for (stream, rng) in [
        ("scenario", serde_json::to_value(&sim.scenario_rng).unwrap()),
        ("main", serde_json::to_value(&sim.main_rng).unwrap()),
        ("mapgen", serde_json::to_value(&sim.mapgen_rng).unwrap()),
    ] {
        assert_eq!(
            rng["state"].as_array().unwrap().len(),
            250,
            "{name}: {stream}"
        );
        assert_eq!(rng, expected[stream], "{name}: full {stream} RNG");
    }
}

pub(in crate::sim::world::techno_ai) struct SuppliedFootFixture {
    pub(in crate::sim::world::techno_ai) sim: Simulation,
    pub(in crate::sim::world::techno_ai) actor: u64,
    pointers: BTreeMap<String, u64>,
    cells: BTreeMap<String, (u16, u16)>,
}

impl SuppliedFootFixture {
    pub(in crate::sim::world::techno_ai) fn id(&self, pointer: &Value) -> Option<u64> {
        let pointer = pointer.as_str().unwrap();
        if pointer == "0x0" {
            None
        } else {
            Some(
                *self
                    .pointers
                    .get(pointer)
                    .unwrap_or_else(|| panic!("unrepresented native object {pointer}")),
            )
        }
    }

    pub(super) fn target(&self, pointer: &Value) -> Option<TargetKind> {
        supplied_target(&self.pointers, &self.cells, pointer)
    }

    pub(super) fn nav(&self, pointer: &Value) -> Option<NavTargetRef> {
        self.target(pointer).map(NavTargetRef::from)
    }
}

fn supplied_target(
    objects: &BTreeMap<String, u64>,
    cells: &BTreeMap<String, (u16, u16)>,
    pointer: &Value,
) -> Option<TargetKind> {
    let pointer = pointer.as_str().unwrap();
    if pointer == "0x0" {
        None
    } else if let Some(&id) = objects.get(pointer) {
        Some(TargetKind::Entity(id))
    } else if let Some(&(x, y)) = cells.get(pointer) {
        Some(TargetKind::Cell(x, y))
    } else {
        panic!("unrepresented native target {pointer}");
    }
}

fn assert_recorded_scores(fixture: &SuppliedFootFixture, rules: &RuleSet, row: &Value) -> usize {
    let name = row["input"]["name"].as_str().unwrap();
    let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
    let object = fixture
        .sim
        .interner
        .object_type(actor.type_ref(), rules)
        .unwrap();
    let coefficients = ThreatCoefficients::resolve(rules, object, HOUSE_SELECTS_OWN_COEFFICIENTS);
    let mut last_score = None;
    let mut compared = 0;
    for event in row["events"].as_array().unwrap() {
        if event["kind"] == "score" {
            last_score = Some(event);
        } else if event["kind"] == "score_before_vhp" {
            let score = last_score.take().unwrap();
            assert_eq!(
                score["caller"], "0x6f870b",
                "{name}: original Evaluate_Candidate score call"
            );
            assert_eq!(fixture.id(&score["this"]), Some(fixture.actor));
            let candidate = fixture
                .id(&Value::String(format!(
                    "0x{:x}",
                    score["args"][0].as_u64().unwrap()
                )))
                .unwrap();
            let actual = calculate_threat_score(
                &fixture.sim.substrate.entities,
                fixture.actor,
                candidate,
                rules,
                &fixture.sim.interner,
                None,
                Some(&fixture.sim.house_alliances),
                coefficients,
                ThreatReference::Coords(xyz(&score["anchor_xyz"])),
                None,
                0,
            )
            .unwrap();

            assert_eq!(
                MaskedX87Chop53::ftol_i32_low_masked(actual),
                signed(&event["eax"]),
                "{name}: original pre-VHP score"
            );
            compared += 1;
        }
    }
    compared
}

fn install_recorded_anytown_query_state(
    fixture: &mut SuppliedFootFixture,
    scene: &crate::headless_scenario::HeadlessScenario,
    row: &Value,
) {
    let name = row["input"]["name"].as_str().unwrap();
    let source = scene.sim();
    *fixture.sim.playfield_bounds = *source.playfield_bounds;
    *fixture.sim.playfield_size_height = *source.playfield_size_height;
    fixture
        .sim
        .session
        .set_map_width_for_test(source.session.map_width());
    fixture
        .sim
        .session
        .set_map_height_for_test(source.session.map_height());
    *fixture.sim.overlay_grid = (*source.overlay_grid).clone();
    let mut terrain = source.resolved_terrain.as_ref().unwrap().clone();
    terrain.test_set_native_allocated_cells(&fixture.cells.values().copied().collect::<Vec<_>>());
    let mut observed = BTreeMap::new();
    for event in row["events"].as_array().unwrap() {
        if event["resolved_cell"].is_object() {
            let cell = &event["resolved_cell"];
            let pointer = cell["pointer"].as_str().unwrap();
            if let Some(previous) = observed.insert(pointer, cell) {
                assert_eq!(previous, cell, "{name}: unchanged native Cell receiver");
            }
        }
    }
    for (pointer, receipt) in &observed {
        let (x, y) = fixture.cells[*pointer];
        assert_eq!(
            json!([x, y]),
            receipt["cell"],
            "{name}: original Cell constructor identity"
        );
        let cell = terrain.cell_mut_for_test(x, y).unwrap();

        assert_eq!(
            i32::from(cell.level),
            signed(&receipt["level"]),
            "{name}: level"
        );
        assert_eq!(
            i32::from(cell.slope_type),
            signed(&receipt["slope"]),
            "{name}: physical slope"
        );
        cell.land_type = signed(&receipt["land"]) as u8;
        let identity = terrain.native_cell_identity((x as i16, y as i16));
        terrain.write_native_cell_flags(identity, receipt["flags"].as_u64().unwrap() as u32);
    }
    install_resolved_terrain_for_new_map(
        &mut fixture.sim.terrain_objects,
        &mut fixture.sim.houses,
        &mut fixture.sim.movement_pass_cache,
        &mut fixture.sim.resolved_terrain,
        &mut fixture.sim.shared_cell_dummy,
        &mut fixture.sim.real_cell_bridge_flags_0x1180,
        &mut fixture.sim.dynamic_terrain_cells,
        &mut fixture.sim.ice_cracks,
        terrain,
    );
    let terrain = fixture.sim.resolved_terrain.as_ref().unwrap();
    let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain);
    let mut zones = crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_map_context(
        &path,
        terrain,
        &[],
        map_size_diamond(
            fixture.sim.playfield_bounds(),
            fixture.sim.playfield_size_height(),
        ),
        *fixture.sim.playfield_bounds,
    );

    for event in row["events"].as_array().unwrap() {
        if event["kind"] == "zone" {
            assert_eq!(event["result_eax"], 2, "{name}: raw crop zone premise");
        }
    }
    zones.test_supply_uniform_raw_zone_rows(2);
    *fixture.sim.zone_grid = Some(zones.into());
    install_fixture_path_grid(&mut fixture.sim.path_grid, Some(&path));
    if row["house_return"].is_object() {
        let state = &row["house_return"];
        let bounds = fixture.sim.playfield_bounds.unwrap();
        assert_eq!(
            json!([
                bounds.base,
                fixture.sim.playfield_size_height.unwrap(),
                bounds.off_fc,
                bounds.off_100,
                bounds.off_104,
                bounds.off_108,
            ]),
            state["map_size_words"],
            "{name}: physical retail Map/LocalSize"
        );
        let terrain = fixture.sim.resolved_terrain.as_ref().unwrap();
        let dummy = &state["before_dummy"];
        terrain
            .stamp_dummy_cell_requested_coord(signed(&dummy["cell"][0]), signed(&dummy["cell"][1]));
        terrain.test_set_dummy_cell_level_slope(
            signed(&dummy["level"]) as i8,
            signed(&dummy["slope"]) as u8,
        );
        let shared = terrain.shared_cell_dummy();
        shared.write_raw_flags(dummy["flags"].as_u64().unwrap() as u32);
        shared.test_set_land_type(signed(&dummy["land"]));
        let owner = fixture
            .sim
            .substrate
            .entities
            .get(fixture.actor)
            .unwrap()
            .owner();
        let house = fixture.sim.houses.get_mut(&owner).unwrap();
        let input = &row["input"]["house_return_control"];
        house.set_base_geometry_for_test(
            Some((
                signed(&input["primary"][0]) as u16,
                signed(&input["primary"][1]) as u16,
            )),
            signed(&input["radius"]),
        );
        house.set_alternate_base_center_for_test((
            signed(&input["alternate"][0]) as u16,
            signed(&input["alternate"][1]) as u16,
        ));
    }
}

pub(in crate::sim::world::techno_ai) fn assert_foot_projection(
    fixture: &SuppliedFootFixture,
    row: &Value,
) {
    let name = row["input"]["name"].as_str().unwrap();
    let expected = &row["after"];
    let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
    assert_eq!(
        actor.mission.current().raw(),
        signed(&expected["mission"]),
        "{name}: mission"
    );
    assert_eq!(
        actor.mission.queued().raw(),
        signed(&expected["queued"]),
        "{name}: queued"
    );
    assert_eq!(
        actor.mission.handler_state(),
        signed(&expected["status"]) as u32,
        "{name}: status"
    );
    assert_eq!(
        actor.mission.ai_counter(),
        signed(&expected["visit"]) as u32,
        "{name}: visit"
    );
    assert_eq!(
        actor.archive_target(),
        fixture.target(&expected["archive"]),
        "{name}: archive"
    );
    assert_eq!(
        actor.attack_target.target(),
        fixture.target(&expected["target"]),
        "{name}: TarCom"
    );
    assert_eq!(
        actor.navigation.nav_com(),
        fixture.nav(&expected["nav"]),
        "{name}: NavCom"
    );
    assert_eq!(
        actor.foot_retarget_after_stop(),
        expected["scan"] != 0,
        "{name}: Foot+688"
    );
    assert_eq!(
        [
            actor.mission.dispatch_timer().start_frame(),
            actor.mission.dispatch_timer().delay()
        ],
        [
            signed(&expected["dispatch"][0]),
            signed(&expected["dispatch"][1])
        ],
        "{name}: dispatch timer"
    );
    assert_eq!(
        [
            actor.passive_scan.timer().start_frame() as i32,
            actor.passive_scan.timer().duration() as i32
        ],
        [
            signed(&expected["targeting_timer"][0]),
            signed(&expected["targeting_timer"][2])
        ],
        "{name}: passive targeting timer"
    );
    let position = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
    assert_eq!(
        [position.x, position.y, position.z],
        xyz(&expected["position"]),
        "{name}: physical XYZ"
    );
    assert_eq!(
        actor.on_bridge(),
        expected["on_bridge"] != 0,
        "{name}: OnBridge"
    );
    assert_eq!(
        actor.mission_leaf.foot_firing_sequence_latch(),
        signed(&expected["firing"]) as u8,
        "{name}: Foot+68D firing"
    );
    if let Some(leaf) = actor.mission_leaf.as_infantry() {
        assert_eq!(leaf.doing(), signed(&expected["doing"]), "{name}: Doing");
        let timer = actor.infantry.as_ref().unwrap().idle_action_timer();
        assert_eq!(
            [timer.start_frame() as i32, timer.duration() as i32],
            [
                signed(&expected["idle_timer"][0]),
                signed(&expected["idle_timer"][2])
            ],
            "{name}: idle timer"
        );
        if expected["frame_f8"].is_number() {
            assert_eq!(
                actor.native_stage().value(),
                signed(&expected["frame_f8"]),
                "{name}: action frame"
            );
        }
        if expected["primary_facing_words"].is_array() {
            assert_eq!(
                actor.body_facing_current(1),
                signed(&expected["primary_facing_words"][0]) as u16,
                "{name}: primary facing"
            );
        }
        if expected["walk_moving"].is_object() {
            assert_eq!(
                crate::sim::movement::motion_query::is_moving(actor),
                Some(expected["walk_moving"]["value"] != 0),
                "{name}: actual Walk IsMoving"
            );
        }
    }
    assert_rng(&fixture.sim, &row["rng_after"], name);
}

fn assert_destination_projection(fixture: &SuppliedFootFixture, row: &Value) {
    let name = row["input"]["name"].as_str().unwrap();
    let expected = &row["after"];
    let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
    assert_eq!(
        actor.navigation.nav_com_aux(),
        fixture.nav(&expected["aux"]),
        "{name}: Foot NavComAux"
    );
    assert_eq!(
        actor.navigation.path_replay().cursor(),
        0,
        "{name}: unchanged supplied path cursor"
    );
    assert_eq!(
        actor.navigation.path_replay().directions(),
        expected["path"]
            .as_array()
            .unwrap()
            .iter()
            .map(|direction| signed(direction) as u8)
            .collect::<Vec<_>>(),
        "{name}: live path head and preserved backing suffix"
    );
    assert_eq!(
        actor.navigation.path_replay().reference_cell(),
        Some((
            signed(&expected["reference_cell"][0]) as i16,
            signed(&expected["reference_cell"][1]) as i16,
        )),
        "{name}: retained Foot reference Cell"
    );
    let queue_count = expected["nav_queue"]["count"].as_u64().unwrap() as usize;
    assert_eq!(
        actor.navigation.nav_queue(),
        expected["nav_queue"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .take(queue_count)
            .map(|pointer| fixture.nav(pointer).unwrap())
            .collect::<Vec<_>>(),
        "{name}: Unit clear versus Infantry preserved navigation vector"
    );

    let path = actor.navigation.path_runtime();
    for (actual, key) in [
        (path.movement_timer(), "movement_timer_words"),
        (path.blocked_timer(), "blocked_timer_words"),
    ] {
        assert_eq!(
            [actual.start_frame(), actual.duration()],
            [signed(&expected[key][0]), signed(&expected[key][2])],
            "{name}: {key} authoritative start/duration"
        );
    }
    assert_eq!(
        path.path_blocked(),
        expected["blocked"] != 0,
        "{name}: blocked"
    );
    assert_eq!(
        path.retries_left(),
        signed(&expected["retry"]) as u32,
        "{name}: retries"
    );
    let (destination, head) = if row["input"]["family"] == "MTNK" {
        let loco = actor
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap();
        (loco.destination(), loco.head_to())
    } else {
        let loco = actor.locomotor.as_ref().unwrap();
        (loco.walk_destination(), loco.step_head())
    };
    let coord = |coord: Option<DriveCoord>| coord.map_or([0, 0, 0], |c| [c.x, c.y, c.z]);
    assert_eq!(
        coord(destination),
        xyz(&expected["locomotor"]["destination"]),
        "{name}: exact target+4C Move_To coordinates"
    );
    assert_eq!(
        coord(head),
        xyz(&expected["locomotor"]["head"]),
        "{name}: retained locomotor paid head"
    );
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(actor),
        Some(expected["locomotor"]["is_moving_al"] != 0),
        "{name}: class IsMoving after Move_To"
    );
    assert_eq!(
        actor.body_facing_current(1),
        signed(&expected["body_facing_words"][0]) as u16,
        "{name}: unchanged primary facing"
    );
    if row["house_return"].is_object() {
        let terrain = fixture.sim.resolved_terrain.as_ref().unwrap();
        let dummy = terrain.shared_cell_dummy();
        let snapshot = dummy.snapshot();
        assert_eq!(
            json!({
                "cell": [snapshot.coord.0, snapshot.coord.1],
                "flags": dummy.raw_flags(),
                "land": dummy.land_type(),
                "level": snapshot.level,
                "slope": snapshot.slope_type,
            }),
            json!({
                "cell": row["house_return"]["after_dummy"]["cell"],
                "flags": row["house_return"]["after_dummy"]["flags"],
                "land": row["house_return"]["after_dummy"]["land"],
                "level": row["house_return"]["after_dummy"]["level"],
                "slope": row["house_return"]["after_dummy"]["slope"],
            }),
            "{name}: shared dummy identity retains native query state"
        );
    }
}

fn run_recorded_handler(
    fixture: &mut SuppliedFootFixture,
    rules: &RuleSet,
    row: &Value,
    ctx: &mut super::super::ObjectAiCtx<'_>,
) {
    let name = row["input"]["name"].as_str().unwrap();
    for event in row["events"].as_array().unwrap() {
        if event["kind"] == "distance" && fixture.id(&event["this"]) == Some(fixture.actor) {
            let pointer = Value::String(format!("0x{:x}", event["args"][0].as_u64().unwrap()));
            let target = fixture.target(&pointer).unwrap();
            assert_eq!(
                object_distance_to(
                    &fixture.sim.substrate.entities,
                    &fixture.sim.substrate.voxel_anims,
                    &fixture.sim.terrain_objects,
                    fixture.sim.resolved_terrain.as_ref(),
                    fixture.actor,
                    target
                ),
                Some(signed(&event["result_eax"])),
                "{name}: original physical distance"
            );
        }
    }
    if row["input"]["dispatch_entry"] == true {
        super::dispatch_foot_mission(&mut fixture.sim, fixture.actor, rules, ctx).unwrap();
    } else {
        let actual = if row["input"]["mission"] == 21 {

            super::MissionHandlerEvaluation::cadence(crate::sim::mission::rescue::mission_rescue(
                &mut fixture.sim,
                rules,
                ctx.overlay_registry,
                fixture.actor,
                &mut ctx.effects,
            ))
        } else {
            assert_eq!(
                row["input"]["mission"], 11,
                "{name}: recorded handler class"
            );
            super::evaluate_foot_area_guard(&mut fixture.sim, fixture.actor, rules, ctx)
        };
        assert_eq!(
            actual.delay,
            signed(&row["returned_eax"]),
            "{name}: original handler return, NavCom {:?}, moving {:?}",
            fixture
                .sim
                .substrate
                .entities
                .get(fixture.actor)
                .unwrap()
                .navigation
                .nav_com(),
            crate::sim::movement::motion_query::is_moving(
                fixture.sim.substrate.entities.get(fixture.actor).unwrap()
            )
        );
    }
    assert_foot_projection(fixture, row);
}

fn native_clock_fixture(sample: &Value) -> crate::sim::stage::StageClass {
    crate::sim::stage::StageClass::from_native_fixture(
        signed(&sample["value"]),
        sample["changed"].as_u64().unwrap() as u8,
        crate::sim::timer::CdTimer::from_raw(
            signed(&sample["timer"]["start"]),
            signed(&sample["timer"]["duration"]),
        ),
        signed(&sample["rate"]),
        signed(&sample["increment"]),
    )
}
