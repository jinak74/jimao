use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_kernel::CellQueryPoint;
use crate::sim::cell_kernel::nearest_cell_object_from;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::docking::bunker_link;
use crate::sim::entity_store::EntityStore;
#[cfg(all(test, tests_sim_c_g))]
use crate::sim::intern::StringInterner;
use crate::sim::movement;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::force_track;
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::entity_occupancy_cells;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::util::direction_tables::facing16_between;
use serde::{Deserialize, Serialize};

const SOUTH_FACING: u16 = 0x8000;

const OCCUPY_SCAN_POINT: CellQueryPoint = CellQueryPoint { x: 0x80, y: 0x80 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BunkerState {

    #[default]
    Idle,

    ClearWait,

    TurnToBuilding,

    TrackStep,

    TurnSouth,

    WallsUp,

    Occupied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BunkerRuntime {
    state: BunkerState,
}

impl BunkerRuntime {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn state(&self) -> BunkerState {
        self.state
    }

    pub(crate) fn occupy(&mut self) {
        self.state = BunkerState::Occupied;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_state_for_test(&mut self, state: BunkerState) {
        self.state = state;
    }

    pub fn idle() -> Self {
        Self {
            state: BunkerState::Idle,
        }
    }
}

pub(crate) fn update_bunker(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    building_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(state) = sim
        .substrate
        .entities
        .get(building_id)
        .and_then(|b| b.building.bunker_runtime.map(|rt| rt.state))
    else {
        return;
    };
    let Some(unit_id) = bunker_partner(&sim.substrate.entities, building_id) else {

        bunker_link::reset_bunker_idle(&mut sim.substrate, building_id);
        bunker_link::queue_guard(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            building_id,
            rules,
        );
        return;
    };

    match state {

        BunkerState::Idle => {
            if arrived_and_stopped(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                building_id,
                unit_id,
            ) {
                scatter_occupy_cell_objects(
                    sim,
                    rules,
                    registry,
                    building_id,
                    unit_id,
                    frame_effects,
                );
                set_state(&mut sim.substrate, building_id, BunkerState::ClearWait);
            }
        }

        BunkerState::ClearWait => {
            if occupy_cells_hold_only(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                building_id,
                unit_id,
            ) {
                if let Some(f) = install_facing(
                    &sim.substrate.entities,
                    sim.resolved_terrain.as_ref(),
                    building_id,
                    unit_id,
                ) {
                    turn_unit(&sim.session, &mut sim.substrate, unit_id, f);
                }
                set_state(&mut sim.substrate, building_id, BunkerState::TurnToBuilding);
            }
        }

        BunkerState::TurnToBuilding => {
            if !is_turning(&sim.substrate.entities, sim.session.binary_frame(), unit_id) {
                start_install_force_track(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &mut sim.substrate,
                    &sim.path_grid,
                    &sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    sim.overlay_grid.as_ref(),
                    sim.session.binary_frame(),
                    rules,
                    registry,
                    building_id,
                    unit_id,
                );
                sim.apply_call_follow_ups(rules, frame_effects);

                set_state(&mut sim.substrate, building_id, BunkerState::TrackStep);
            }
        }

        BunkerState::TrackStep => {
            if arrived_and_stopped(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                building_id,
                unit_id,
            ) {
                turn_unit(&sim.session, &mut sim.substrate, unit_id, SOUTH_FACING);
                set_state(&mut sim.substrate, building_id, BunkerState::TurnSouth);
            }
        }

        BunkerState::TurnSouth => {
            if !is_turning(&sim.substrate.entities, sim.session.binary_frame(), unit_id) {
                bunker_link::emit_bunker_wall_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.building_upgrade_art_names,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.bunker_wall_events,
                    &mut sim.expiry_listeners,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    building_id,
                    true,
                    rules,
                );
                set_state(&mut sim.substrate, building_id, BunkerState::WallsUp);
            }
        }

        BunkerState::WallsUp => {
            bunker_link::install_bunker_link(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_outputs,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                building_id,
                unit_id,
                rules,
            );
        }
        BunkerState::Occupied => {}
    }
}

fn bunker_partner(entities: &EntityStore, building_id: u64) -> Option<u64> {
    let building = entities.get(building_id)?;
    let partner = building
        .bunker
        .occupant()
        .or(building.seldom.radio_contacts.slot(0))?;
    entities
        .get(partner)
        .is_some_and(|unit| unit.category() == EntityCategory::Unit)
        .then_some(partner)
}

fn set_state(substrate: &mut ObjectSubstrate, building_id: u64, state: BunkerState) {
    if let Some(b) = substrate.entities.get_mut(building_id)
        && let Some(rt) = b.building.bunker_runtime.as_mut()
    {
        rt.state = state;
    }
}

fn turn_unit(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    unit_id: u64,
    facing: u16,
) {
    let frame = session.binary_frame();
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.body_facing.set(facing, frame);
    }
}

fn is_turning(entities: &EntityStore, binary_frame: u32, unit_id: u64) -> bool {
    let frame = binary_frame;
    entities
        .get(unit_id)
        .is_some_and(|u| u.body_facing.is_rotating(frame))
}

fn arrived_and_stopped(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    building_id: u64,
    unit_id: u64,
) -> bool {
    entities.get(unit_id).is_some_and(|unit| {
        occupancy.first_building_on_layer(
            unit.position.rx(),
            unit.position.ry(),
            movement::locomotor::MovementLayer::Ground,
        ) == Some(building_id)
            && movement::motion_query::is_moving(unit) != Some(true)
    })
}

fn occupy_cell_object(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    building_id: u64,
    cell: (u16, u16),
) -> Option<u64> {
    nearest_cell_object_from(
        occupancy,
        entities,
        cell,
        OCCUPY_SCAN_POINT,
        MovementLayer::Ground,
        Some(building_id),
    )
}

fn occupy_cells_hold_only(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    building_id: u64,
    unit_id: u64,
) -> bool {
    let Some(building) = entities.get(building_id) else {
        return true;
    };
    entity_occupancy_cells(building).into_iter().all(|cell| {
        occupy_cell_object(occupancy, entities, building_id, cell)
            .is_none_or(|object| object == unit_id)
    })
}

fn scatter_occupy_cell_objects(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    building_id: u64,
    unit_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return;
    };
    let cells = entity_occupancy_cells(building);
    let centre = object_get_coords(building, sim.resolved_terrain.as_ref());
    for cell in cells {
        let Some(object) = occupy_cell_object(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            building_id,
            cell,
        ) else {
            continue;
        };
        if object == unit_id {
            continue;
        }
        if let Err(cause) = sim.scatter(
            object,
            Some(centre),
            ScatterFlags::new(true, false),
            rules,
            registry,
            frame_effects,
        ) {
            log::debug!("bunker occupy-cell object {object} did not scatter: {cause}");
        }
    }
}

fn install_facing(
    entities: &EntityStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    building_id: u64,
    unit_id: u64,
) -> Option<u16> {
    let terrain = resolved_terrain;
    let building = object_get_coords(entities.get(building_id)?, terrain);
    let unit = object_get_coords(entities.get(unit_id)?, terrain);
    Some(facing16_between([building.x, building.y], [unit.x, unit.y]).wrapping_add(0x7FFF))
}

fn start_install_force_track(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    building_id: u64,
    unit_id: u64,
) {
    let Some(building) = substrate.entities.get(building_id) else {
        return;
    };
    let head = object_get_coords(building, resolved_terrain.as_ref());
    let Some(unit) = substrate.entities.get(unit_id) else {
        return;
    };
    let current = unit.body_facing_current(binary_frame);
    let track = match ((u32::from(current) >> 7) + 1) & 0x1FE {
        0x40 => 0x43,
        0xC0 => 0x44,
        0x1C0 => 0x46,
        _ => 0x45,
    };
    force_track(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        unit_id,
        track,
        head,
        rules,
        registry,
    );

    if let Some(unit) = substrate.entities.get_mut(unit_id) {
        unit.foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::sim::combat::Health;
    use crate::sim::docking::bunker_link::BunkerLink;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::RevealOutcome;

    fn rules() -> RuleSet {
        rules_with_foundation("1x1")
    }

    fn rules_with_foundation(foundation: &str) -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(
            &crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=TANK\n\n[InfantryTypes]\n\n[AircraftTypes]\n\n\
             [BuildingTypes]\n0=NATBNK\n\n\
             [TANK]\nStrength=400\nArmor=heavy\nSpeed=6\nBunkerable=yes\nPrimary=120mm\n\n\
             [NATBNK]\nStrength=1000\nArmor=heavy\nBunker=yes\n",
            ),
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "[NATBNK]\nFoundation={foundation}\n"
            )),
        )
        .expect("rules parse")
    }

    fn spawn_bunker(entities: &mut EntityStore, interner: &mut StringInterner, sid: u64) {
        let owner_id = interner.intern("Americans");
        let type_id = interner.intern("NATBNK");
        let mut ge = GameEntity::new_at_frame_zero_for_test(
            sid,
            10,
            10,
            0,
            0,
            owner_id,
            Health::new(1000),
            type_id,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        ge.building.bunker_runtime = Some(BunkerRuntime::idle());
        entities.insert(ge);
    }

    fn spawn_tank_on(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        rx: u16,
        ry: u16,
    ) {
        let owner_id = interner.intern("Americans");
        let type_id = interner.intern("TANK");
        let mut ge = GameEntity::new_at_frame_zero_for_test(
            sid,
            rx,
            ry,
            0,
            0,
            owner_id,
            Health::new(400),
            type_id,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        ge.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        ge.locomotor
            .as_mut()
            .unwrap()
            .ensure_installed_track_state();
        entities.insert(ge);
    }

    fn rt(entities: &EntityStore, id: u64) -> BunkerRuntime {
        entities.get(id).unwrap().building.bunker_runtime.unwrap()
    }

    fn prepare_install(substrate: &mut ObjectSubstrate, building: u64, state: BunkerState) {
        substrate
            .entities
            .get_mut(building)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 1);
        substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, building);
        set_state(substrate, building, state);
    }

    #[test]
    fn bunker_install_waits_for_retained_move_without_navcom() {
        use crate::sim::components::TrackProgress;
        use crate::sim::movement::track_process::TrackFamily;

        let rules = rules_with_foundation("2x2");
        let mut sim = Simulation::new();
        spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".into());
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 11, 11);
        let centre = object_get_coords(sim.substrate.entities.get(2).unwrap(), None);
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        unit.position.put_location(centre);
        unit.body_facing = movement::FacingClass::new(0x6000, 5);
        let loco = unit.locomotor.as_mut().unwrap();
        loco.store_track_destination(TrackFamily::Drive, Some(centre));
        loco.store_track_head(TrackFamily::Drive, None);
        loco.store_track_progress(TrackFamily::Drive, TrackProgress::for_test(-1, 0, false, 0));
        prepare_install(&mut sim.substrate, 2, BunkerState::TrackStep);

        update_bunker(&mut sim, &rules, None, 2, &mut FrameEffects::default());
        assert_eq!(
            rt(&sim.substrate.entities, 2).state(),
            BunkerState::TrackStep
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(object_get_coords(unit, None), centre);
        assert_eq!(unit.navigation.nav_com(), None);
        assert_eq!(
            unit.locomotor
                .as_ref()
                .unwrap()
                .track_destination(TrackFamily::Drive),
            Some(centre)
        );
        assert_eq!(movement::motion_query::is_moving(unit), Some(true));
        assert_eq!(unit.body_facing.destination(), 0x6000);
    }

    fn retail_bunker_rules() -> Option<RuleSet> {
        let mut rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = [
            "NATBNK_A",
            "NATBNK_B",
            "NATBNK_AD",
            "NATBNK_BD",
            "NATBNK_A2",
            "NATBNK_B2",
            "NATBNK_A2D",
            "NATBNK_B2D",
        ]
        .map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        Some(rules)
    }

    fn retail_bunker_entry(rules: &RuleSet, start: (u16, u16)) -> (Simulation, u64, u64) {
        use crate::sim::command::{Command, CommandEnvelope};

        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x458E50);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, rules)
            .unwrap();
        let tank = sim
            .spawn_object("LTNK", "Americans", start.0, start.1, 0, rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));
        (sim, bunker, tank)
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_tank_bunker_entry_completes_through_full_world_frames() {
        let Some(rules) = retail_bunker_rules() else {
            return;
        };
        let starts = [
            (6, 6),
            (10, 6),
            (14, 6),
            (14, 10),
            (14, 14),
            (10, 14),
            (6, 14),
            (6, 10),
        ];
        for (batched, start) in [false, true]
            .into_iter()
            .flat_map(|batched| starts.map(|start| (batched, start)))
        {
            let (mut sim, bunker, tank) = retail_bunker_entry(&rules, start);
            if batched {
                *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
                crate::sim::movement::path_batch::batch_path_searches(&mut sim.path_batch);
            }
            let case = format!("{start:?}, {}", if batched { "batched" } else { "serial" });

            let mut trace = Vec::new();
            let mut previous = None;
            let mut previous_xy = movement::ground_pose::position_world_xy(
                &sim.substrate.entities.get(tank).unwrap().position,
            );
            let mut sliding = false;
            let mut slide_samples = 0;
            for _ in 0..600 {
                let commands = sim.take_due_commands();
                let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
                sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
                let state = rt(&sim.substrate.entities, bunker).state();
                let xy = movement::ground_pose::position_world_xy(
                    &sim.substrate.entities.get(tank).unwrap().position,
                );
                if sliding {
                    let step = (xy[0] - previous_xy[0])
                        .abs()
                        .max((xy[1] - previous_xy[1]).abs());
                    if step > 0 {
                        slide_samples += 1;
                    }
                    assert!(
                        step <= 64,
                        "entry from {case} jumped {step} leptons in one frame"
                    );
                }
                previous_xy = xy;
                sliding = state == BunkerState::TrackStep;
                if previous != Some(state) {
                    let unit = sim.substrate.entities.get(tank).unwrap();
                    trace.push(format!(
                        "frame={} state={state:?} coord={:?} mission={:?} moving={:?}",
                        sim.session.binary_frame(),
                        object_get_coords(unit, sim.resolved_terrain.as_ref()),
                        unit.mission.current(),
                        movement::motion_query::is_moving(unit)
                    ));
                    previous = Some(state);
                }
                if state == BunkerState::Occupied {
                    break;
                }
            }
            let unit = sim.substrate.entities.get(tank).unwrap();
            assert!(
                slide_samples >= 3,
                "entry from {case} must drive through intermediate positions"
            );
            assert_eq!(
                rt(&sim.substrate.entities, bunker).state(),
                BunkerState::Occupied,
                "entry from {case} stalled: {trace:#?}; position={:?} moving={:?} nav={:?}",
                object_get_coords(unit, sim.resolved_terrain.as_ref()),
                movement::motion_query::is_moving(unit),
                unit.navigation.nav_com()
            );
            assert_eq!(unit.bunker.link(), BunkerLink::Installed(bunker));
            assert_eq!(
                unit.body_facing_current(sim.session.binary_frame()),
                SOUTH_FACING
            );
            let building = sim.substrate.entities.get(bunker).unwrap();
            assert_eq!(building.bunker.occupant(), Some(tank));
            assert!(
                building.building_art.anim_slots()[10].is_some(),
                "entry from {case}: front wall animation"
            );
            assert!(
                building.building_art.anim_slots()[11].is_some(),
                "entry from {case}: rear wall animation"
            );
        }
    }

    #[test]
    fn retail_tank_bunker_entry_with_a_rocketeer_over_the_bunker() {
        use crate::sim::command::{Command, CommandEnvelope};

        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = ["NATBNK_A", "NATBNK_B", "NATBNK_AD", "NATBNK_BD"].map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x458E50);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let rocketeer = sim
            .spawn_object("JUMPJET", "Americans", 14, 10, 0, &rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::Move {
                entity_id: rocketeer,
                target_rx: 10,
                target_ry: 10,
            },
        ));
        let mut airborne = false;
        for _ in 0..400 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let Some(flyer) = sim.substrate.entities.get(rocketeer) else {
                break;
            };
            airborne |= flyer.position.rx().abs_diff(10) <= 1
                && flyer.position.ry().abs_diff(10) <= 1
                && crate::sim::movement::air_movement::current_fly_height(
                    flyer,
                    sim.resolved_terrain.as_ref(),
                ) > 0;
            if airborne
                && sim.substrate.occupancy.get(10, 10).is_none_or(|cell| {
                    cell.iter_layer(movement::locomotor::MovementLayer::Ground)
                        .all(|entry| entry.entity_id != rocketeer)
                })
            {
                break;
            }
        }
        let flyer_over = sim.substrate.entities.get(rocketeer).is_some_and(|flyer| {
            flyer.position.rx().abs_diff(10) <= 1 && flyer.position.ry().abs_diff(10) <= 1
        });
        assert!(
            airborne && flyer_over,
            "the Rocketeer must hold over the bunker before the tank is ordered in"
        );

        let tank = sim
            .spawn_object("LTNK", "Americans", 6, 10, 0, &rules)
            .unwrap();
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));
        let mut trace = Vec::new();
        let mut previous = None;
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let state = rt(&sim.substrate.entities, bunker).state();
            if previous != Some(state) {
                let unit = sim.substrate.entities.get(tank).unwrap();
                let flyer = sim.substrate.entities.get(rocketeer).unwrap();
                trace.push(format!(
                    "frame={} state={state:?} tank=({},{}) mission={:?} moving={:?} nav={:?} \
                     flyer=({},{}) z={:?} listed={:?}",
                    sim.session.binary_frame(),
                    unit.position.rx(),
                    unit.position.ry(),
                    unit.mission.current(),
                    movement::motion_query::is_moving(unit),
                    unit.navigation.nav_com(),
                    flyer.position.rx(),
                    flyer.position.ry(),
                    flyer.position.exact_z_leptons(),
                    sim.substrate.occupancy.get(10, 10).map(|cell| cell
                        .iter_layer(movement::locomotor::MovementLayer::Ground)
                        .map(|entry| entry.entity_id)
                        .collect::<Vec<_>>()),
                ));
                previous = Some(state);
            }
            if state == BunkerState::Occupied {
                break;
            }
        }
        assert_eq!(
            rt(&sim.substrate.entities, bunker).state(),
            BunkerState::Occupied,
            "entry under a hovering Rocketeer stalled: {trace:#?}"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::Installed(bunker)
        );
    }

    fn assert_entry_completes_under_hovering_air(air_type: &str, air_owner: &str) {
        use crate::sim::command::{Command, CommandEnvelope};

        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = ["NATBNK_A", "NATBNK_B", "NATBNK_AD", "NATBNK_BD"].map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x458E50);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let flyer_id = sim
            .spawn_object(air_type, air_owner, 14, 10, 0, &rules)
            .unwrap();

        let sender = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            sender,
            sim.session.tick() + 1,
            Command::Move {
                entity_id: flyer_id,
                target_rx: 10,
                target_ry: 10,
            },
        ));
        let mut airborne = false;
        for _ in 0..400 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let Some(flyer) = sim.substrate.entities.get(flyer_id) else {
                break;
            };
            airborne |= flyer.position.rx().abs_diff(10) <= 1
                && flyer.position.ry().abs_diff(10) <= 1
                && crate::sim::movement::air_movement::current_fly_height(
                    flyer,
                    sim.resolved_terrain.as_ref(),
                ) > 0;
            if airborne
                && sim.substrate.occupancy.get(10, 10).is_none_or(|cell| {
                    cell.iter_layer(movement::locomotor::MovementLayer::Ground)
                        .all(|entry| entry.entity_id != flyer_id)
                })
            {
                break;
            }
        }
        let flyer_over = sim.substrate.entities.get(flyer_id).is_some_and(|flyer| {
            flyer.position.rx().abs_diff(10) <= 1 && flyer.position.ry().abs_diff(10) <= 1
        });
        assert!(
            airborne && flyer_over,
            "the {air_type} must hold over the bunker before the tank is ordered in"
        );

        let owner = sim.interner.intern("Americans");
        let tank = sim
            .spawn_object("LTNK", "Americans", 6, 10, 0, &rules)
            .unwrap();
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));
        let mut trace = Vec::new();
        let mut previous = None;
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let state = rt(&sim.substrate.entities, bunker).state();
            if previous != Some(state) {
                let unit = sim.substrate.entities.get(tank).unwrap();
                let flyer = sim
                    .substrate
                    .entities
                    .get(flyer_id)
                    .map(|flyer| {
                        format!(
                            "flyer=({},{}) z={:?} moving={:?}",
                            flyer.position.rx(),
                            flyer.position.ry(),
                            flyer.position.exact_z_leptons(),
                            movement::motion_query::is_moving(flyer),
                        )
                    })
                    .unwrap_or_else(|| "flyer=retired".to_owned());
                trace.push(format!(
                    "frame={} state={state:?} tank=({},{}) mission={:?} moving={:?} nav={:?} {flyer}",
                    sim.session.binary_frame(),
                    unit.position.rx(),
                    unit.position.ry(),
                    unit.mission.current(),
                    movement::motion_query::is_moving(unit),
                    unit.navigation.nav_com(),
                ));
                previous = Some(state);
            }
            if state == BunkerState::Occupied {
                break;
            }
        }
        assert_eq!(
            rt(&sim.substrate.entities, bunker).state(),
            BunkerState::Occupied,
            "entry under a hovering {air_type} stalled: {trace:#?}"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::Installed(bunker)
        );
    }

    #[test]
    fn retail_tank_bunker_entry_with_an_enemy_rocketeer_over_the_bunker() {
        assert_entry_completes_under_hovering_air("JUMPJET", "Russians");
    }

    #[test]
    fn retail_tank_bunker_entry_with_a_floating_disc_over_the_bunker() {
        assert_entry_completes_under_hovering_air("DISK", "Americans");
    }

    #[test]
    fn a_bunkered_tank_deploys_out_of_its_bunker() {
        use crate::sim::command::{Command, CommandEnvelope};

        let Some(rules) = retail_bunker_rules() else {
            return;
        };
        let (mut sim, bunker, tank) = retail_bunker_entry(&rules, (10, 6));
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            if rt(&sim.substrate.entities, bunker).state() == BunkerState::Occupied {
                break;
            }
        }
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::Installed(bunker)
        );
        assert!(crate::sim::deploy::can_deploy_slash_unload(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            tank,
            &rules
        ));
        let inside = movement::ground_pose::position_world_xy(
            &sim.substrate.entities.get(tank).unwrap().position,
        );

        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::DeployMcv { entity_id: tank },
        ));
        let mut left = false;
        for _ in 0..300 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let unit = sim.substrate.entities.get(tank).unwrap();
            let xy = movement::ground_pose::position_world_xy(&unit.position);
            if unit.bunker.link() == BunkerLink::None
                && sim
                    .substrate
                    .entities
                    .get(bunker)
                    .unwrap()
                    .bunker
                    .occupant()
                    == None
                && (xy[0] - inside[0]).abs().max((xy[1] - inside[1]).abs()) > 256
            {
                left = true;
                break;
            }
        }
        assert!(
            left,
            "the tank drives out of the bunker it was released from"
        );
    }

    #[test]
    fn retail_tank_bunker_install_steps_on_the_bunkers_repair_visits() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::mission::{MissionId, MissionType};

        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = ["NATBNK_A", "NATBNK_B", "NATBNK_AD", "NATBNK_BD"].map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x458E50);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("LTNK", "Americans", 6, 10, 0, &rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));

        let repair = MissionId::from_known(MissionType::Repair);
        let mut changes = Vec::new();
        let mut previous = BunkerState::Idle;
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let state = rt(&sim.substrate.entities, bunker).state();
            if state != previous {
                let building = sim.substrate.entities.get(bunker).unwrap();
                changes.push((
                    sim.session.binary_frame(),
                    state,
                    building.mission.current(),
                ));
                previous = state;
            }
            if state == BunkerState::Occupied {
                break;
            }
        }
        let states: Vec<BunkerState> = changes.iter().map(|&(_, state, _)| state).collect();
        assert_eq!(
            states,
            [
                BunkerState::ClearWait,
                BunkerState::TurnToBuilding,
                BunkerState::TrackStep,
                BunkerState::TurnSouth,
                BunkerState::WallsUp,
                BunkerState::Occupied,
            ],
            "{changes:?}"
        );
        for pair in changes.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            assert!(
                gap >= 15 && gap % 15 == 0,
                "steps fall on the 15-frame Repair visits: {changes:?}"
            );
        }
        for &(_, state, mission) in &changes {
            assert_eq!(mission, repair, "{state:?} steps in Repair: {changes:?}");
        }
        assert_eq!(
            changes[5].0 - changes[4].0,
            15,
            "the link follows the walls by one visit: {changes:?}"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::Installed(bunker)
        );
    }

    #[test]
    fn retail_bunkered_tank_killed_in_place_clears_the_bunkers_walls() {
        use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
        use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::world::SimSoundEvent;

        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = [
            "NATBNK_A",
            "NATBNK_B",
            "NATBNK_AD",
            "NATBNK_BD",
            "NATBNK_A2",
            "NATBNK_B2",
            "NATBNK_A2D",
            "NATBNK_B2D",
        ]
        .map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x459470);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("LTNK", "Americans", 6, 10, 0, &rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            if rt(&sim.substrate.entities, bunker).state() == BunkerState::Occupied {
                break;
            }
        }
        {
            let building = sim.substrate.entities.get(bunker).unwrap();
            assert_eq!(
                rt(&sim.substrate.entities, bunker).state(),
                BunkerState::Occupied
            );
            assert_eq!(building.bunker.occupant(), Some(tank));
            assert!(
                building.building_art.anim_slots()[10].is_some(),
                "front wall up"
            );
            assert!(
                building.building_art.anim_slots()[11].is_some(),
                "rear wall up"
            );
        }
        sim.sound_events.clear_for_test();

        let attacker = sim.spawn_object("E1", "Russians", 9, 9, 0, &rules).unwrap();
        let source_house = sim
            .substrate
            .entities
            .get(attacker)
            .map(|entity| entity.owner());
        let warhead = sim.interner.intern("Super");
        let event = EntityDamageEvent::direct_receiver(
            tank,
            600,
            0,
            attacker,
            source_house,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        let _ = commit_entities(
            &mut sim,
            &mut ReceiverRun::default(),
            &[event],
            None,
            &rules,
            None,
            &mut Vec::new(),
        );

        let building = sim.substrate.entities.get(bunker).unwrap();
        assert_eq!(
            building.bunker.occupant(),
            None,
            "occupant cleared at the kill instant"
        );
        assert_eq!(
            rt(&sim.substrate.entities, bunker).state(),
            BunkerState::Idle
        );
        assert!(
            building.building_art.anim_slots()[10].is_none(),
            "front wall down"
        );
        assert!(
            building.building_art.anim_slots()[11].is_none(),
            "rear wall down"
        );
        assert!(
            building.building_art.anim_slots()[12].is_some(),
            "front wall closing anim"
        );
        assert!(
            building.building_art.anim_slots()[13].is_some(),
            "rear wall closing anim"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::None,
            "the dying unit's link clears before its death frame"
        );
        assert_eq!(
            sim.sound_events
                .iter()
                .filter(|event| matches!(event, SimSoundEvent::BunkerWallsDown { .. }))
                .count(),
            1,
            "ClearBunker plays the walls-down sound once"
        );
        assert_eq!(sim.bunker_wall_events.len(), 1);
        assert!(!sim.bunker_wall_events[0].up);
        assert_eq!(sim.bunker_wall_events[0].building_id, bunker);
    }

    #[test]
    fn retail_bunker_install_same_cell_still_tracks_to_foundation_center() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let mut sim = Simulation::new();
        spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 10, 10);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .type_facts
            .set_foundation_for_test(
                retail
                    .rules
                    .object("NATBNK")
                    .unwrap()
                    .foundation
                    .clone()
                    .into(),
            );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        let building = sim.substrate.entities.get(2).unwrap();

        let center = movement::ground_pose::object_get_coords(building, None);
        let location = movement::ground_pose::object_location(building, None);
        assert_ne!(
            center, location,
            "retail NATBNK has a multi-cell foundation"
        );
        start_install_force_track(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            &retail.rules,
            None,
            2,
            1,
        );
        let drive = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .locomotor
            .as_ref()
            .and_then(|loco| loco.selected_drive_runtime())
            .and_then(|runtime| runtime.retained())
            .expect("installed Drive runtime");
        assert_eq!(drive.head_to(), Some(center));
        assert_eq!(drive.destination(), Some(center));
    }

    #[test]
    fn gsi_04_05_bunker_force_track_stores_exact_building_head_and_premark() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 9, 10);
        {
            let building = sim.substrate.entities.get_mut(2).unwrap();
            building
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(96));
            building
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(160));
        }
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));

        start_install_force_track(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            &rules,
            None,
            2,
            1,
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        let exact_head = crate::sim::components::DriveCoord {
            x: 10 * 256 + 96,
            y: 10 * 256 + 160,
            z: 0,
        };
        let drive = unit
            .locomotor
            .as_ref()
            .and_then(|loco| loco.selected_drive_runtime())
            .and_then(|runtime| runtime.retained())
            .expect("Drive runtime");
        assert_eq!(drive.destination(), Some(exact_head));
        assert_eq!(drive.head_to(), Some(exact_head));
        assert!(sim.substrate.occupancy.contains_entity(9, 10, 1));
        assert!(!sim.substrate.occupancy.contains_entity(10, 10, 1));
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(9, 10)
                & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
            crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(10, 10)
                & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
            crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
            "assignment premarks the exact building-head cell without moving the object list"
        );
    }

    #[test]
    fn install_machine_reaches_occupied_with_supplied_track_completion() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 10, 10);
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        prepare_install(&mut sim.substrate, 2, BunkerState::Idle);

        update_bunker(
            &mut sim,
            &rules,
            None,
            2,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::ClearWait);

        update_bunker(
            &mut sim,
            &rules,
            None,
            2,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            rt(&sim.substrate.entities, 2).state,
            BunkerState::TurnToBuilding
        );

        let session = &mut *sim.session;
        session.set_binary_frame_for_test(
            session.binary_frame()
                + u32::from(
                    sim.substrate
                        .entities
                        .get(1)
                        .unwrap()
                        .body_facing
                        .timer_duration(),
                ),
        );
        update_bunker(
            &mut sim,
            &rules,
            None,
            2,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::TrackStep);

        let unit = sim.substrate.entities.get_mut(1).unwrap();
        let loco = unit.locomotor.as_mut().unwrap();
        assert!(loco.store_track_head(movement::track_process::TrackFamily::Drive, None));
        assert!(loco.store_track_destination(movement::track_process::TrackFamily::Drive, None));
        update_bunker(
            &mut sim,
            &rules,
            None,
            2,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::TurnSouth);
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .body_facing
                .destination(),
            SOUTH_FACING
        );

        let frame = sim.session.binary_frame();
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .body_facing
            .snap(SOUTH_FACING, frame);

        update_bunker(
            &mut sim,
            &rules,
            None,
            2,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::WallsUp);
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
        assert_eq!(sim.bunker_wall_events.iter().filter(|e| e.up).count(), 1);

        update_bunker(
            &mut sim,
            &rules,
            None,
            2,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::Occupied);
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            Some(1)
        );
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::Installed(2)
        );
        assert!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .in_logic_vector
                .is_member(),
            "installed unit remains in LogicVector"
        );
        let installed = sim.substrate.entities.get(1).unwrap();
        assert!(installed.lifecycle.object_alive());
        assert!(!installed.lifecycle.in_limbo());
        assert!(installed.lifecycle.cell_marked());
        assert_eq!(
            sim.bunker_wall_events.iter().filter(|e| e.up).count(),
            1,
            "exactly one walls-up anim event on install"
        );
    }

    #[test]
    fn arrival_waits_for_the_bunker_cell_and_a_stopped_locomotor() {
        let rules = rules();
        for (waiting, next) in [
            (BunkerState::Idle, BunkerState::ClearWait),
            (BunkerState::TrackStep, BunkerState::TurnSouth),
        ] {
            let mut sim = Simulation::new();
            spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
            spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 9, 10);
            assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
            assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
            prepare_install(&mut sim.substrate, 2, waiting);
            let tick = |sim: &mut Simulation| {
                update_bunker(
                    sim,
                    &rules,
                    None,
                    2,
                    &mut crate::sim::world::FrameEffects::default(),
                )
            };

            tick(&mut sim);
            assert_eq!(
                rt(&sim.substrate.entities, 2).state,
                waiting,
                "not in its cell"
            );

            let unit = sim.substrate.entities.get_mut(1).unwrap();
            unit.position.set_rx_for_test(10);
            assert!(unit.locomotor.as_mut().unwrap().store_track_destination(
                movement::track_process::TrackFamily::Drive,
                Some(crate::sim::components::DriveCoord::cell(10, 10, 0)),
            ));
            assert!(unit.locomotor.as_mut().unwrap().store_track_head(
                movement::track_process::TrackFamily::Drive,
                Some(crate::sim::components::DriveCoord::cell(10, 10, 0)),
            ));
            tick(&mut sim);
            assert_eq!(
                rt(&sim.substrate.entities, 2).state,
                waiting,
                "still moving"
            );

            let unit = sim.substrate.entities.get_mut(1).unwrap();
            assert!(
                unit.locomotor
                    .as_mut()
                    .unwrap()
                    .store_track_destination(movement::track_process::TrackFamily::Drive, None)
            );
            assert!(
                unit.locomotor
                    .as_mut()
                    .unwrap()
                    .store_track_head(movement::track_process::TrackFamily::Drive, None,)
            );
            tick(&mut sim);
            assert_eq!(rt(&sim.substrate.entities, 2).state, next);
        }
    }

    #[test]
    fn install_without_its_unit_resets_and_queues_guard() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 10, 10);
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));

        set_state(&mut sim.substrate, 2, BunkerState::Idle);
        update_bunker(&mut sim, &rules, None, 2, &mut FrameEffects::default());
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::Idle);
        assert_eq!(
            sim.substrate
                .entities
                .get(2)
                .unwrap()
                .seldom
                .radio_contacts
                .slot(0),
            None
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().mission.queued(),
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard)
        );
    }

    #[test]
    fn install_scatters_occupy_cell_objects_once_then_waits_for_them() {
        let mut sim = Simulation::new();
        let rules = rules_with_foundation("2x2");

        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 2);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".into());
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 1, 10, 10);
        spawn_tank_on(&mut sim.substrate.entities, &mut sim.interner, 3, 11, 11);
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(3), RevealOutcome::Revealed { .. }));
        prepare_install(&mut sim.substrate, 2, BunkerState::Idle);

        update_bunker(&mut sim, &rules, None, 2, &mut FrameEffects::default());
        assert_eq!(rt(&sim.substrate.entities, 2).state, BunkerState::ClearWait);
        assert!(
            sim.substrate
                .entities
                .get(3)
                .unwrap()
                .navigation
                .nav_com()
                .is_some(),
            "the arrival visit scatters the occupy cell's object"
        );
        assert!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .navigation
                .nav_com()
                .is_none(),
            "the installing tank is not scattered"
        );

        sim.substrate
            .entities
            .get_mut(3)
            .unwrap()
            .navigation
            .set_nav_com_for_test(None);
        update_bunker(&mut sim, &rules, None, 2, &mut FrameEffects::default());
        assert_eq!(
            rt(&sim.substrate.entities, 2).state,
            BunkerState::ClearWait,
            "waits while an object holds an occupy cell"
        );
        assert!(
            sim.substrate
                .entities
                .get(3)
                .unwrap()
                .navigation
                .nav_com()
                .is_none(),
            "state 1 scatters no one"
        );

        sim.substrate.occupancy.remove(11, 11, 3);
        update_bunker(&mut sim, &rules, None, 2, &mut FrameEffects::default());
        assert_eq!(
            rt(&sim.substrate.entities, 2).state,
            BunkerState::TurnToBuilding
        );
    }
}
