use crate::map::entities::EntityCategory;
use crate::sim::components::DriveCoord;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};

pub(crate) fn current_fly_speed(type_speed: i32, fraction: NativeF64Bits) -> i32 {
    X::ftol_i32_low_masked(X::mul(
        X::load_i32(type_speed),
        X::load_f64(fraction).expect("constructor-owned Fly speed is finite"),
    ))
}

pub(crate) const MIN_CREEP_SPEED: NativeF64Bits = NativeF64Bits::from_bits(0x3fa9_9999_9999_999a);

const DEFAULT_SLOWDOWN_DISTANCE: i32 = 500;

#[derive(Debug, Clone, Copy)]
pub(crate) struct FlySlowFacts {

    pub aircraft: bool,

    pub locked: bool,

    pub fly_by: bool,

    pub strafe_or_fighter: bool,

    pub ammo: i32,
}

pub(crate) fn fly_may_slow(landing: bool, cruise: bool, facts: &FlySlowFacts) -> bool {
    if facts.aircraft && facts.locked {
        return false;
    }
    if landing || !cruise {
        return true;
    }
    if facts.aircraft && facts.fly_by {
        return false;
    }
    if facts.aircraft && !facts.strafe_or_fighter {
        return true;
    }
    facts.ammo == 0
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FlySpeedFacts {

    pub health: i32,

    pub height: i32,

    pub distance: i32,
    pub slow: FlySlowFacts,

    pub hunter_seeker: bool,

    pub target: bool,

    pub slowdown_distance: i32,
}

pub(crate) fn fly_speed_facts(
    entity: &crate::sim::game_entity::GameEntity,
    distance: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> FlySpeedFacts {
    let aircraft = entity.category() == EntityCategory::Aircraft;
    let object =
        rules_context.and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));
    let strafe_or_fighter = aircraft
        && rules_context
            .zip(object)
            .is_some_and(|((rules, _), object)| {
                object.fighter
                    || crate::sim::combat::combat_weapon::aircraft_strafes(
                        rules,
                        object,
                        entity.veterancy.rank(),
                    )
            });
    FlySpeedFacts {
        health: entity.health.current(),
        height: current_fly_height(entity, terrain),
        distance,
        slow: FlySlowFacts {
            aircraft,
            locked: entity
                .mission_leaf
                .as_aircraft()
                .is_some_and(|leaf| leaf.action_latch() != 0),
            fly_by: aircraft && object.is_some_and(|o| o.fly_by),
            strafe_or_fighter,
            ammo: entity.ammo().map_or(-1, |a| a.current()),
        },
        hunter_seeker: object.is_some_and(|o| o.hunter_seeker),
        target: entity.attack_target.target().is_some(),
        slowdown_distance: object.map_or(DEFAULT_SLOWDOWN_DISTANCE, |o| o.slowdown_distance),
    }
}

pub(crate) fn fly_coordinate_admitted(entity: &crate::sim::game_entity::GameEntity) -> bool {
    !entity.locomotor.as_ref().is_some_and(|l| !l.is_powered())
        && !super::locomotor_owner::owner_is_warping(entity)
}

pub(crate) fn fly_status(entity: &crate::sim::game_entity::GameEntity) -> Option<i32> {
    let state = entity.locomotor.as_ref()?.fly_runtime()?;
    Some(if state.landing() {
        1
    } else if state.taking_off() {
        0
    } else if super::motion_query::is_moving(entity) == Some(true) {
        2
    } else {
        3
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AirMovementTickStats {

    pub arrivals: u32,

    pub impact: bool,

    pub touched_down: bool,

    pub bridge_state_changed: bool,
}

pub fn current_fly_height(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> i32 {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    queried_flight_height(entity, cells.as_ref())
}

pub fn aircraft_landing_base(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &crate::sim::entity_store::EntityStore,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> i32 {
    crate::sim::aircraft::landing_base::landing_base(entity, entities, rules_context)
}

pub fn queried_flight_height(
    entity: &crate::sim::game_entity::GameEntity,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> i32 {
    let Some(z) = entity.position.exact_z_leptons() else {
        return 0;
    };
    object_height_in_query(
        DriveCoord {
            z,
            ..super::ground_pose::position_world_coord(&entity.position)
        },
        entity.on_bridge(),
        cells,
    )
}

pub fn object_height_in_query(
    coord: DriveCoord,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> i32 {
    match cells.and_then(|cells| super::ground_pose::query_surface_z(cells, coord, on_bridge).ok())
    {
        Some(surface) => coord.z.wrapping_sub(surface),
        None => super::ground_pose::height_at_z(coord.z, 0, on_bridge),
    }
}

pub(crate) fn is_low_flying(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    query_flight_predicate(entity, cells.as_ref(), rules_context, false)
}

pub(crate) fn is_low_flying_in_query(
    entity: &crate::sim::game_entity::GameEntity,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    query_flight_predicate(entity, Some(cells), rules_context, false)
}

pub(crate) fn is_high_flying(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    query_flight_predicate(entity, cells.as_ref(), rules_context, true)
}

pub fn is_high_flying_in_query(
    entity: &crate::sim::game_entity::GameEntity,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    query_flight_predicate(entity, Some(cells), rules_context, true)
}

fn query_flight_predicate(
    entity: &crate::sim::game_entity::GameEntity,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    high: bool,
) -> bool {
    if let Some(moving) = missile_flight_override(entity, rules_context) {

        return moving == high;
    }
    object_flight_predicate(
        entity.lifecycle.cell_marked(),
        || queried_flight_height(entity, cells),
        high,
    )
}

pub fn object_flight_predicate(marked: bool, height: impl FnOnce() -> i32, high: bool) -> bool {

    marked && (height() >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32) == high
}

fn missile_flight_override(
    entity: &crate::sim::game_entity::GameEntity,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Option<bool> {
    if entity.category() == EntityCategory::Aircraft
        && rules_context.is_some_and(|(rules, interner)| {

            let name = interner.resolve(entity.type_ref());
            name.eq_ignore_ascii_case(&rules.missile_spawn.v3.type_name)
                || name.eq_ignore_ascii_case(&rules.missile_spawn.dmisl.type_name)
        })
    {

        return Some(entity.locomotor.as_ref().is_some_and(|locomotor| {
            locomotor
                .rocket_runtime()
                .is_some_and(super::rocket_movement::RocketRuntime::is_moving_now)
        }));
    }
    None
}

pub(crate) fn type_flight_level(
    entity: &crate::sim::game_entity::GameEntity,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> i32 {
    rules_context.map_or(500, |(rules, interner)| {
        interner
            .object_type(entity.type_ref(), rules)
            .map_or(rules.general.flight_level, |object| {
                object.flight_level(rules.general.flight_level)
            })
    })
}

pub(crate) fn update_fly_height(
    entity: &mut crate::sim::game_entity::GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> super::fly_height::HeightOutput {
    let xy = super::ground_pose::position_world_xy(&entity.position);
    let ground_z = super::ground_pose::ground_surface_z_at(xy, false, terrain, None).unwrap_or(0);
    let bridge_deck_z = terrain.and_then(|grid| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(grid);
        let cell = cells.lookup_world(xy[0], xy[1]);
        (cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0)
            .then(|| super::ground_pose::deck_surface_z(&cells, cell, ground_z))
    });
    let object =
        rules_context.and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));
    let flight_level = type_flight_level(entity, rules_context);
    let has_passenger = entity.category() == crate::map::entities::EntityCategory::Aircraft
        && entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| cargo.count() != 0);
    let world_z = super::ground_pose::object_world_z_leptons(entity, terrain);
    let on_bridge = entity.on_bridge();
    let loco = entity
        .locomotor
        .as_mut()
        .expect("Fly process owns a locomotor");
    let output = loco
        .fly_runtime()
        .expect("Fly process owns Fly state")
        .step_height(super::fly_height::HeightInput {
            world_z,
            ground_z,
            on_bridge,
            bridge_deck_z,
            health: entity.health.current(),
            has_passenger,
            is_dropship: object.is_some_and(|o| o.is_dropship),
            flight_level,
            hunter_seeker: rules_context
                .filter(|(rules, _)| rules.ares_form())
                .and_then(|(rules, _)| {
                    let o = object.filter(|o| o.hunter_seeker)?;
                    Some(o.techno_combat().hunter_seeker_climb(rules.ares_general()))
                }),
        });
    entity.position.put_z(output.world_z);
    entity.on_bridge.store(output.on_bridge);
    output
}

#[cfg(all(test, any(tests_sim_movement, tests_sim_a_b)))]
pub(crate) mod tests {
    use super::*;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::{AirMovePhase, LocomotorState};
    use crate::util::fixed_math::SIM_ONE;

    pub(crate) fn fly_moving(entity: &GameEntity) -> bool {
        entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .is_some_and(crate::sim::movement::fly_height::FlyRuntime::moving)
    }

    #[test]
    fn unit_over_a_depressed_lane_is_grounded_on_the_bridge() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{NativeCellQuery, test_flat_cell, test_grid};

        let mut terrain = test_grid(12, 12, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if (x, y) == (6, 7) { 0 } else { 4 };
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((6, 6), 0, true),
            BridgeStampFamily::Nesw,
        );
        let cells = NativeCellQuery::canonical(&terrain);
        let point = DriveCoord {
            x: 6 * 256 + 128,
            y: 7 * 256 + 128,
            z: 832,
        };
        let height = || object_height_in_query(point, true, Some(&cells));
        assert_eq!(height(), 0);
        assert!(!object_flight_predicate(true, height, true));
    }

    #[test]
    fn fly_move_to_a_cell_retains_its_centre_and_ascends() {
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
        entity.locomotor = Some(make_fly_loco());
        sim.substrate.entities.insert(entity);
        *sim.interner = crate::sim::intern::test_interner();

        let ok = crate::sim::world::Simulation::move_air_coordinate(
            &mut sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.sound_events,
            &sim.resolved_terrain,
            1,
            crate::sim::movement::target_cell_coord(20, 15, None),
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        assert!(ok);

        let e = sim.substrate.entities.get(1).expect("has entity");
        let fly = e.locomotor.as_ref().and_then(|l| l.fly_runtime()).unwrap();
        assert!(fly.moving());
        let destination = fly.destination();
        assert_eq!(
            (destination.x, destination.y),
            (20 * 256 + 128, 15 * 256 + 128)
        );
        assert!(e.navigation.path_replay().remaining_directions().is_empty());

        let loco = e.locomotor.as_ref().expect("has loco");
        assert_eq!(
            loco.air_phase(current_fly_height(e, sim.resolved_terrain.as_ref())),
            AirMovePhase::Ascending
        );
    }

    #[test]
    fn a_jumpjet_order_does_not_write_the_fly_phase() {

        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
                 [VehicleTypes]\n0=SHAD\n\
                 [SHAD]\nStrength=300\nSpeed=12\nROT=5\n\
                 Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
                 SpeedType=Hover\nMovementZone=Fly\nJumpjetSpeed=30\n",
            ))
            .expect("Jumpjet Unit rules");
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object("SHAD", "Americans", 10, 10, 0, &rules)
            .expect("Jumpjet Unit");

        sim.assign_destination_represented(
            id,
            Some(crate::sim::components::NavTargetRef::cell(20, 15)),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("the Unit setter takes the cell");

        let e = sim.substrate.entities.get(id).expect("has entity");
        assert_eq!(
            crate::sim::movement::motion_query::is_moving(e),
            Some(true),
            "the order itself is accepted"
        );
        assert_eq!(
            e.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(20, 15))
        );
        let runtime = e
            .locomotor
            .as_ref()
            .and_then(|l| l.jumpjet_runtime())
            .expect("jumpjet runtime");
        assert!(runtime.moving());
        assert_eq!(
            runtime.destination(),
            crate::sim::components::DriveCoord {
                x: 20 * 256 + 128,
                y: 15 * 256 + 128,
                z: 0
            }
        );
        assert_eq!(
            e.locomotor
                .as_ref()
                .unwrap()
                .air_phase(current_fly_height(e, sim.resolved_terrain.as_ref())),
            AirMovePhase::Landed
        );
    }

    #[test]
    fn fly_move_to_its_own_cell_still_moves() {
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
        entity.locomotor = Some(make_fly_loco());
        sim.substrate.entities.insert(entity);
        *sim.interner = crate::sim::intern::test_interner();

        let ok = crate::sim::world::Simulation::move_air_coordinate(
            &mut sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.sound_events,
            &sim.resolved_terrain,
            1,
            crate::sim::movement::target_cell_coord(10, 10, None),
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        assert!(ok);

        let e = sim.substrate.entities.get(1).expect("has entity");
        assert!(fly_moving(e));
    }

    fn make_fly_loco() -> LocomotorState {
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Fly);
        loco.fly_runtime_mut()
            .unwrap()
            .set_target_speed_for_test(SIM_ONE);
        loco
    }

    #[test]
    fn test_fly_speed_ramp() {
        let mut fly = crate::sim::movement::fly_height::FlyRuntime::default();
        fly.set_target_speed_for_test(SIM_ONE);

        for native_paid in [3, 7, 10, 13, 17, 20, 24, 27, 31, 34] {
            fly.ramp_speed();
            assert_eq!(current_fly_speed(35, fly.current_speed()), native_paid);
        }
        assert_ne!(fly.current_speed(), NativeF64Bits::ONE);
        fly.ramp_speed();
        assert_eq!(fly.current_speed(), NativeF64Bits::ONE);
        assert_eq!(current_fly_speed(35, fly.current_speed()), 35);
    }

    #[test]
    fn test_fly_speed_ramp_decel() {
        let mut fly = crate::sim::movement::fly_height::FlyRuntime::default();
        fly.set_current_speed_for_test(SIM_ONE);
        for _ in 0..10 {
            fly.ramp_speed();
        }
        assert_eq!(fly.current_speed(), NativeF64Bits::POSITIVE_ZERO);
    }

}

#[cfg(all(test, tests_sim_movement))]
#[path = "object_flight_tests.rs"]
mod object_flight_tests;
