use std::hash::{Hash, Hasher};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::door::DoorPhase;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionTimer, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::building_enter_idle_mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingGateRuntime {
    hold_timer: MissionTimer,
}

impl Default for BuildingGateRuntime {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl BuildingGateRuntime {

    pub(crate) fn at_frame(frame: u32) -> Self {
        Self {
            hold_timer: MissionTimer::armed(frame, 0),
        }
    }

    pub(crate) fn hash_state(self, hasher: &mut impl Hasher) {
        self.hold_timer.duration().hash(hasher);
        self.hold_timer.start_frame().hash(hasher);
    }
}

pub(crate) fn request_gate_open_for_cell(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    cell: (u16, u16),
    mover_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(mover_owner) = substrate.entities.get(mover_id).map(|m| m.owner()) else {
        return true;
    };
    let Some(occ) = substrate.occupancy.get(cell.0, cell.1) else {
        return true;
    };
    let others = || {
        occ.iter_layer(MovementLayer::Ground)
            .filter_map(|occupant| (occupant.entity_id != mover_id).then_some(occupant.entity_id))
    };

    if !others().any(|id| substrate.entities.category_of(id) == Some(EntityCategory::Structure)) {
        return true;
    }
    let candidates: Vec<u64> = others().collect();
    for candidate_id in candidates {
        let Some(candidate) = substrate.entities.get(candidate_id) else {
            continue;
        };
        if candidate.category() != EntityCategory::Structure
            || !interner
                .object_type(candidate.type_ref(), rules)
                .is_some_and(|obj| obj.gate)
        {
            continue;
        }
        if alliances.is_allied(interner, candidate.owner(), mover_owner) {

            if candidate.mission.effective().known() != Some(MissionType::Open)
                || matches!(
                    candidate.door_phase(),
                    DoorPhase::Closing | DoorPhase::ClosedStable
                )
            {
                let now = binary_frame;
                let readiness = LiveReadyInputProvider { rules };
                let _ = substrate.mission_assign_exact(candidate_id, MissionId::NONE, now);
                let _ = mission_queue_exact(
                    &substrate.occupancy,
                    &mut substrate.entities,
                    interner,
                    houses,
                    terrain,
                    binary_frame,
                    candidate_id,
                    MissionId::from_known(MissionType::Open),
                    0,
                    now,
                    &readiness,
                );
                let _ = substrate.mission_commence_exact(candidate_id, now);
                return false;
            }
            return candidate.is_open_gate();
        }
        if candidate.is_open_gate() {
            return true;
        }
    }
    true
}

#[cfg(any(test, feature = "test-support"))]
pub fn request_gate_open_for_test(
    sim: &mut Simulation,
    cell: (u16, u16),
    mover_id: u64,
    rules: &RuleSet,
) -> bool {
    request_gate_open_for_cell(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        cell,
        mover_id,
        rules,
    )
}

fn footprint_has_other_object(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    id: u64,
    foundation: &crate::rules::foundation::Foundation,
) -> bool {
    let Some(gate) = entities.get(id) else {
        return false;
    };
    let (rx, ry) = (gate.position.rx(), gate.position.ry());
    crate::sim::crew_survival::foundation_cells(rx, ry, foundation).any(|(rx, ry)| {
        occupancy.get(rx, ry).is_some_and(|occ| {
            occ.iter_layer(MovementLayer::Ground)
                .any(|occupant| occupant.entity_id != id)
        })
    })
}

pub(crate) fn mission_open(
    object_placement_scope_depth: u32,
    buildup_bypass: bool,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some(entity) = substrate.entities.get(id) else {
        return 0;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let now = binary_frame;
    let ares = rules.ares_form();
    if !object.gate {

        let readiness = LiveReadyInputProvider { rules };
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            houses,
            terrain,
            binary_frame,
            id,
            MissionId::from_known(MissionType::Guard),
            0,
            now,
            &readiness,
        );
        return 1;
    }
    let status = entity.mission.handler_state();
    let phase = entity.door_phase();
    let deploy_ticks = object.deploy_time_ticks;
    let hold_ticks = object.gate_close_delay_ticks;
    match status {
        0 => {

            let entity = substrate.entities.get_mut(id).unwrap();
            if phase == DoorPhase::OpenStable {
                entity.mission.set_handler_state(2);
                entity
                    .building
                    .building_gate
                    .get_or_insert_with(Default::default)
                    .hold_timer
                    .arm(now, hold_ticks);
                return Simulation::mission_rate_epilogue_for(
                    &mut *rng,
                    &*substrate,
                    rules,
                    id,
                    MissionType::Open,
                );
            }
            let opened = if phase == DoorPhase::Closing {
                entity.reverse_door(now);
                false
            } else if phase != DoorPhase::Opening {
                entity.open_door(deploy_ticks, now);
                true
            } else {
                false
            };
            entity.mission.set_handler_state(1);
            entity
                .building
                .building_gate
                .get_or_insert_with(Default::default)
                .hold_timer
                .arm(now, hold_ticks);

            if ares && opened {
                play_gate_sound(
                    &substrate.entities,
                    &mut *sounds,
                    terrain,
                    id,
                    object,
                    false,
                    rules,
                );
            }
            0
        }
        1 | 4 => {

            if status == 1
                && phase == DoorPhase::OpenStable
                && let Some(entity) = substrate.entities.get_mut(id)
            {
                entity.mission.set_handler_state(2);
            }
            if phase == DoorPhase::ClosedStable {

                building_enter_idle_mode(
                    &substrate.occupancy,
                    &mut substrate.entities,
                    interner,
                    object_placement_scope_depth,
                    buildup_bypass,
                    houses,
                    terrain,
                    binary_frame,
                    id,
                    false,
                    rules,
                );
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.mission.set_handler_state(5);
                }
            }

            0
        }
        2 => {
            let obstructed = footprint_has_other_object(
                &substrate.occupancy,
                &substrate.entities,
                id,
                &object.foundation,
            );
            let entity = substrate.entities.get_mut(id).unwrap();
            let gate = entity
                .building
                .building_gate
                .get_or_insert_with(Default::default);
            if obstructed {

                gate.hold_timer.arm(now, hold_ticks);
            } else if gate.hold_timer.due(now) {
                entity.mission.set_handler_state(3);
            }
            Simulation::mission_rate_epilogue_for(
                &mut *rng,
                &*substrate,
                rules,
                id,
                MissionType::Open,
            )
        }
        3 => {

            let entity = substrate.entities.get_mut(id).unwrap();
            entity.close_door(deploy_ticks, now);
            entity.mission.set_handler_state(4);
            if ares {
                play_gate_sound(
                    &substrate.entities,
                    &mut *sounds,
                    terrain,
                    id,
                    object,
                    true,
                    rules,
                );
            }
            0
        }

        _ => Simulation::mission_rate_epilogue_for(
            &mut *rng,
            &*substrate,
            rules,
            id,
            MissionType::Open,
        ),
    }
}

fn play_gate_sound(
    entities: &EntityStore,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    object: &crate::rules::object_type::ObjectType,
    up: bool,
    rules: &RuleSet,
) {
    let sound = object
        .building_type_ext()
        .gate_sound(up)
        .unwrap_or(rules.general.gate_sound(up));
    let (Some(sound), Some(entity)) = (sound, entities.get(id)) else {
        return;
    };
    let event =
        crate::sim::world::SimSoundEvent::voc_at_location(rules.sound_name(sound), entity, terrain);
    sounds.emit(event);
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::test_flat_ground_grid;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::test_interner;
    use crate::sim::mission::MissionDispatchTimer;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::occupancy::CellListInsertion;
    use crate::sim::rng::SimRng;
    use serde_json::{Value, json};

    const GATE: u64 = 100;
    const MOVER: u64 = 1;

    fn native_mission(value: &Value) -> MissionId {
        match value.as_str() {
            Some("none") => MissionId::NONE,
            Some("guard") => MissionId::from_known(MissionType::Guard),
            Some(name) => panic!("unknown native mission {name}"),
            None => MissionId::from_raw(value.as_i64().unwrap() as i32),
        }
    }

    fn native_fixture(row: &Value) -> (Simulation, RuleSet) {
        let input = &row["input"];
        let frame = input["frame"].as_u64().unwrap_or(100) as u32;
        let seed = input["seed"].as_u64().unwrap_or(1);
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Open]\nRate={}\n[Guard]\nRate=.030\nAARate=.016\n\
             [VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=GATE\n\
             [MTNK]\nStrength=1000\nSpeed=4\n\
             [GATE]\nStrength=1000\nFoundation=2x2\nGate={}\n\
             DeployTime={}\nGateCloseDelay={}\nHasStupidGuardMode=no\n",
            input["rate"].as_str().unwrap_or(".016"),
            if input["gate"].as_bool().unwrap_or(true) {
                "yes"
            } else {
                "no"
            },
            input["deploy"].as_str().unwrap_or(".044"),
            input["close_delay"].as_str().unwrap_or(".2"),
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(seed);
        sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(24));
        sim.session.set_binary_frame_for_test(frame);
        let owner = sim.interner.intern("Americans");
        let ty = sim.interner.intern("GATE");
        let mut gate = GameEntity::new_at_frame_for_test(
            GATE,
            12,
            12,
            0,
            0,
            owner,
            Health::new(1000),
            ty,
            EntityCategory::Structure,
            0,
            0,
            false,
            frame,
        );
        let object = rules.object("GATE").unwrap();
        let phase = input["phase"].as_str().unwrap_or("closed");
        if matches!(phase, "open" | "closing") {
            gate.open_door(0, frame);
            gate.advance_door(frame);
        }
        let door_start = input["door_start"].as_u64().unwrap_or(u64::from(frame)) as u32;
        match phase {
            "opening" => gate.open_door(object.deploy_time_ticks, door_start),
            "closing" => gate.close_door(object.deploy_time_ticks, door_start),
            "closed" | "open" => {}
            other => panic!("unknown native phase {other}"),
        }
        let hold = &row["initial"]["hold"];
        gate.building.building_gate = Some(BuildingGateRuntime {
            hold_timer: MissionTimer::armed(
                hold[0].as_i64().unwrap() as u32,
                hold[1].as_i64().unwrap() as u32,
            ),
        });
        gate.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(input["current"].as_i64().unwrap_or(24) as i32),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(input["queue"].as_i64().unwrap_or(-1) as i32),
            movement_bypass_latch: 0,
            handler_state: input["status"].as_u64().unwrap() as u32,
            mission_start_frame: frame,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::from_raw(frame as i32, 0),
        });
        gate.mission_leaf
            .set_building_ready_latch(input["ready"].as_u64().unwrap_or(0) as u8);

        gate.lifecycle.set_in_limbo_for_test(false);
        gate.lifecycle.set_cell_marked_for_test(true);
        gate.set_in_playfield(true);
        sim.substrate.entities.insert(gate);
        let mover_type = sim.interner.intern("MTNK");
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_for_test(
                MOVER,
                8,
                8,
                0,
                0,
                owner,
                Health::new(1000),
                mover_type,
                EntityCategory::Unit,
                0,
                0,
                false,
                frame,
            ));

        for y in 12..14 {
            for x in 12..14 {
                sim.substrate.occupancy.add(
                    x,
                    y,
                    GATE,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::AppendBuilding,
                );
            }
        }
        if let Some(blocker) = input["blocker"].as_str() {
            sim.substrate
                .entities
                .get_mut(MOVER)
                .unwrap()
                .health
                .set_for_test(input["blocker_health"].as_i64().unwrap_or(1000) as i32);
            sim.substrate.occupancy.add(
                12,
                12,
                MOVER,
                if blocker == "ground" {
                    MovementLayer::Ground
                } else {
                    MovementLayer::Bridge
                },
                None,
                CellListInsertion::PrependNonBuilding,
            );
        }
        *sim.main_rng = SimRng::new(seed);
        *sim.scenario_rng = SimRng::new(seed);
        *sim.mapgen_rng = SimRng::new(seed);
        (sim, rules)
    }

    fn assert_native_state(entities: &EntityStore, native: &Value, context: &str) {
        let entity = entities.get(GATE).unwrap();
        assert_eq!(
            entity.mission.current(),
            native_mission(&native["mission"]),
            "{context}: current"
        );
        assert_eq!(
            entity.mission.queued(),
            native_mission(&native["queued"]),
            "{context}: queue"
        );
        assert_eq!(
            entity.mission.handler_state(),
            native["status"].as_i64().unwrap() as u32,
            "{context}: handler cursor"
        );
        assert_eq!(
            entity.mission.mission_start_frame(),
            native["mission_start"].as_u64().unwrap() as u32,
            "{context}: mission start"
        );
        let phase = match entity.door_phase() {
            DoorPhase::ClosedStable => [0, 0],
            DoorPhase::Opening => [1, 1],
            DoorPhase::OpenStable => [0, 1],
            DoorPhase::Closing => [1, 0],
        };
        assert_eq!(json!(phase), native["phase"], "{context}: Door bytes");
        let door = entity.door_timer_fields();
        assert_eq!(
            json!([door.0, door.1, door.2]),
            native["door"],
            "{context}: Door timer"
        );
        let hold = entity.building.building_gate.unwrap().hold_timer;

        assert_eq!(
            json!([
                hold.start_frame() as i32,
                hold.duration() as i32,
                hold.duration() as i32
            ]),
            native["hold"],
            "{context}: hold clock and nominal value"
        );
        let timer = entity.mission.dispatch_timer();
        assert_eq!(
            json!([timer.start_frame(), timer.delay()]),
            native["timer"],
            "{context}: dispatch timer"
        );
        assert_eq!(
            entity.mission.ai_counter(),
            native["counter"].as_u64().unwrap() as u32,
            "{context}: mission counter"
        );
        assert_eq!(
            u64::from(entity.building_ready_latch()),
            native["ready"].as_u64().unwrap(),
            "{context}: ready latch"
        );
    }

    fn assert_native_rng(
        scenario_rng: &SimRng,
        main_rng: &SimRng,
        mapgen_rng: &SimRng,
        native: &Value,
        context: &str,
    ) {
        for (name, rng) in [
            ("main", main_rng.native_state_hex()),
            ("scenario", scenario_rng.native_state_hex()),
            ("mapgen", mapgen_rng.native_state_hex()),
        ] {
            assert_eq!(rng, native[name], "{context}: full {name} state");
        }
    }

    fn fixture() -> (Simulation, RuleSet) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=GAGATE_A\n\
             [MTNK]\nSpeed=4\n\
             [GAGATE_A]\nFoundation=3x1\nGate=yes\nDeployTime=.044\nGateCloseDelay=.2\n",
        ))
        .unwrap();
        let mut sim = Simulation::with_seed(17);
        sim.substrate
            .entities
            .insert(GameEntity::test_default(1, "MTNK", "Americans", 8, 10));
        let mut gate = GameEntity::test_default_of_category(
            100,
            "GAGATE_A",
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        );
        gate.building.building_gate = Some(BuildingGateRuntime::default());
        sim.substrate.entities.insert(gate);
        *sim.interner = test_interner();
        sim.substrate.occupancy.add(
            10,
            10,
            100,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        (sim, rules)
    }

    #[test]
    fn a_gate_draws_its_door_progress_while_open() {
        let (mut sim, _) = fixture();
        let frame_at = |sim: &Simulation, frame: u32| {
            crate::sim::building_art::gate_open_body_frame(
                sim.substrate.entities.get(GATE).unwrap(),
                9,
                1000,
                0.5,
                frame,
            )
        };
        let gate = sim.substrate.entities.get_mut(GATE).unwrap();
        gate.health = Health::new(1000);
        gate.open_door(10, 0);
        assert_eq!(frame_at(&sim, 5), None, "not on Mission Open");
        sim.substrate
            .mission_assign_exact(GATE, MissionId::from_known(MissionType::Open), 0)
            .unwrap();
        for (frame, stage) in [(0, 0), (1, 0), (5, 4), (9, 8), (10, 8)] {
            assert_eq!(frame_at(&sim, frame), Some(stage), "opening at {frame}");
        }
        let gate = sim.substrate.entities.get_mut(GATE).unwrap();
        gate.advance_door(10);
        assert_eq!(frame_at(&sim, 12), Some(8), "open");
        let gate = sim.substrate.entities.get_mut(GATE).unwrap();
        gate.close_door(10, 20);
        for (frame, stage) in [(20, 8), (21, 8), (25, 5), (29, 1), (30, 0)] {
            assert_eq!(frame_at(&sim, frame), Some(stage), "closing at {frame}");
        }
        let gate = sim.substrate.entities.get_mut(GATE).unwrap();
        gate.health = Health::new(500);
        assert_eq!(frame_at(&sim, 25), Some(15), "yellow health");
        let gate = sim.substrate.entities.get_mut(GATE).unwrap();
        gate.advance_door(30);
        assert_eq!(frame_at(&sim, 31), None, "closed");
    }

    #[test]
    fn an_open_gates_cell_admits_an_infantry_sublocation() {
        let (mut sim, rules) = fixture();
        *sim.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(
            32,
            32,
            crate::map::resolved_terrain::test_loader_clear_cell,
        ));

        sim.substrate.raw_cell_occupation.mark_ground(
            10,
            10,
            crate::sim::cell_kernel::INFANTRY_OCCUPATION_OBJECT_BIT,
        );
        let pick = |sim: &mut Simulation, x: i32, y: i32| {
            crate::sim::movement::bump_crush::pick_infantry_sublocation(
                sim.resolved_terrain.as_ref(),
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &rules,
                &sim.interner,
                &mut sim.scenario_rng,
                crate::sim::components::DriveCoord {
                    x: 10 * 256 + x,
                    y: 10 * 256 + y,
                    z: 0,
                },
            )
        };
        let rng = sim.scenario_rng.logical_state();
        assert_eq!(
            pick(&mut sim, 200, 40),
            None,
            "a closed Gate's cell refuses"
        );
        assert_eq!(pick(&mut sim, 128, 128), None);
        assert_eq!(
            sim.scenario_rng.logical_state(),
            rng,
            "0x00481298 refuses before the centre row draw"
        );
        request_gate_open_for_cell(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            (10, 10),
            1,
            &rules,
        );
        let gate = sim.substrate.entities.get_mut(100).unwrap();
        gate.open_door(0, 0);
        gate.advance_door(0);
        assert!(sim.substrate.entities.get(100).unwrap().is_open_gate());
        let rng = sim.scenario_rng.logical_state();
        assert_eq!(pick(&mut sim, 200, 40), Some((2, false)));
        assert_eq!(sim.scenario_rng.logical_state(), rng, "NE draws nothing");
        assert!(pick(&mut sim, 128, 128).is_some());
        assert_ne!(
            sim.scenario_rng.logical_state(),
            rng,
            "an admitted centre request draws its row (0x0048138A)"
        );
    }

    #[test]
    fn ares_gate_sounds_take_the_type_sound_before_the_rules_one() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str(
            "[AudioVisual]\nGateDown=Rules\nGateUp=Rules\n[BuildingTypes]\n0=GATE\n\
             [GATE]\nStrength=1000\nFoundation=2x2\nGate=yes\nDeployTime=.044\n\
             GateDownSound=Down\n",
        );
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=Rules\n1=Down\n",
        ));
        rules.bind_type_sound_references(&ini, &sounds);
        let mut sim = Simulation::with_seed(1);
        sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(24));
        sim.session.set_binary_frame_for_test(100);
        let owner = sim.interner.intern("Americans");
        let ty = sim.interner.intern("GATE");
        let mut gate = GameEntity::new_at_frame_for_test(
            GATE,
            12,
            12,
            0,
            0,
            owner,
            Health::new(1000),
            ty,
            EntityCategory::Structure,
            0,
            0,
            false,
            100,
        );
        gate.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Open),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 100,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::from_raw(100, 0),
        });
        sim.substrate.entities.insert(gate);
        let played = |sim: &mut Simulation| {
            sim.sound_events
                .take_for_test()
                .into_iter()
                .filter_map(|event| match event {
                    crate::sim::world::SimSoundEvent::VocAt { sound_id, .. } => {
                        Some(sound_id.name_in(&rules).to_string())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            mission_open(
                sim.object_placement_scope_depth(),
                sim.buildup_bypass_active(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.scenario_rng,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                GATE,
                &rules
            ),
            0
        );
        assert_eq!(played(&mut sim), ["Down"]);
        sim.substrate
            .entities
            .get_mut(GATE)
            .unwrap()
            .mission
            .set_handler_state(3);
        mission_open(
            sim.object_placement_scope_depth(),
            sim.buildup_bypass_active(),
            &mut sim.substrate,
            &sim.interner,
            &mut sim.scenario_rng,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            GATE,
            &rules,
        );
        assert_eq!(played(&mut sim), ["Rules"]);
    }

    #[test]
    fn footprint_sees_only_another_ground_object() {
        for (blocker, obstructed) in [
            (None, false),
            (Some("ground"), true),
            (Some("bridge"), false),
        ] {
            let row =
                json!({"input": {"status": 0, "blocker": blocker}, "initial": {"hold": [0, 0]}});
            let (sim, rules) = native_fixture(&row);
            let foundation = &rules.object("GATE").unwrap().foundation;
            assert_eq!(
                footprint_has_other_object(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    GATE,
                    foundation
                ),
                obstructed,
                "{blocker:?}"
            );
        }
    }
}
