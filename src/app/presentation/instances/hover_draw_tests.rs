use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;

const RAMP: u8 = 1;
const CELL: (u16, u16) = (10, 10);

fn ramp_terrain() -> ResolvedTerrainGrid {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    terrain
        .cell_mut_for_test(CELL.0, CELL.1)
        .unwrap()
        .slope_type = RAMP;
    terrain
}

fn hover_on_ramp(terrain: &ResolvedTerrainGrid, type_id: &str, height: i32) -> GameEntity {
    let mut entity = GameEntity::test_default(1, type_id, "Americans", CELL.0, CELL.1);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    let centre = DriveCoord {
        x: i32::from(CELL.0) * 256 + 128,
        y: i32::from(CELL.1) * 256 + 128,
        z: 0,
    };
    let ground = crate::sim::movement::ground_pose::query_ground_height(
        &NativeCellQuery::isolated(terrain),
        centre,
    )
    .unwrap();
    entity.position.put_location(DriveCoord {
        z: ground + height,
        ..centre
    });
    entity
}

fn on(terrain: &ResolvedTerrainGrid, entity: &GameEntity) -> ObjectRecord {
    ObjectRecord::of_test_in(
        entity,
        Some(terrain),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    )
}

fn committed_unit_shadow(
    terrain: &ResolvedTerrainGrid,
    entity: &GameEntity,
) -> Option<crate::render::unit_shadow::UnitShadowPose> {
    let record = on(terrain, entity);
    let geometry =
        VehicleGeometry::read(&record, EntityDrawBand::Air, 0, None, None, None, || true);
    lifted_unit_shadow_pose(&record, terrain, &geometry, 0)
}

fn body_slope(
    terrain: &ResolvedTerrainGrid,
    entity: &GameEntity,
    angles: [f32; 2],
) -> UnitRenderSlopeState {
    unit_render_slope_state(
        Some(terrain),
        &on(terrain, entity),
        0,
        EntityDrawBand::Ground,
        angles,
    )
}

fn shadow_slope(terrain: &ResolvedTerrainGrid, entity: &GameEntity) -> u8 {
    committed_unit_shadow(terrain, entity).unwrap().slope
}

#[test]
fn a_teleporter_draws_level_on_a_ramp_and_its_shadow_lies_on_it() {
    let terrain = ramp_terrain();
    let mut miner = hover_on_ramp(&terrain, "CMIN", 0);
    miner.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
    assert_eq!(
        body_slope(&terrain, &miner, [0.; 2]),
        UnitRenderSlopeState::Stable(0)
    );
    assert_eq!(
        unit_shadow_slope(
            Some(&NativeCellQuery::isolated(&terrain)),
            miner.on_bridge(),
            [
                i32::from(CELL.0) * 256 + 128,
                i32::from(CELL.1) * 256 + 128,
                0
            ],
        ),
        RAMP
    );
}

#[test]
fn a_powered_hover_draws_level_and_only_an_unpowered_one_takes_its_cell_slope() {
    let terrain = ramp_terrain();
    let cells = NativeCellQuery::isolated(&terrain);
    let height = |entity: &GameEntity| {
        crate::sim::movement::air_movement::queried_flight_height(entity, Some(&cells))
    };

    let resting = hover_on_ramp(&terrain, "SAPC", 0);
    assert_eq!(height(&resting), 0);
    let slope = body_slope(&terrain, &resting, [0.; 2]);
    assert_eq!(slope, UnitRenderSlopeState::Stable(0), "powered byte");
    assert_eq!(shadow_slope(&terrain, &resting), RAMP);

    let mut replacement = ramp_terrain();
    replacement
        .cell_mut_for_test(CELL.0, CELL.1)
        .unwrap()
        .slope_type = 4;
    assert_eq!(shadow_slope(&replacement, &resting), 4);
    assert!(ground_pose_with_angles(&ObjectRecord::of_test(&resting), slope, 0, [0.; 2]).is_none());
    assert!(turret_images_cached(
        &ObjectRecord::of_test(&resting),
        slope
    ));

    let mut aloft = hover_on_ramp(&terrain, "SAPC", 1);
    aloft.locomotor.as_mut().unwrap().power_off();
    assert_eq!(height(&aloft), 1);
    assert_eq!(
        body_slope(&terrain, &aloft, [0.; 2]),
        UnitRenderSlopeState::Stable(0),
        "an unpowered Hover still above its surface"
    );

    let mut settled = hover_on_ramp(&terrain, "SAPC", 0);
    settled.locomotor.as_mut().unwrap().power_off();
    let slope = body_slope(&terrain, &settled, [0.; 2]);
    assert_eq!(slope, UnitRenderSlopeState::Stable(RAMP));
    assert_eq!(shadow_slope(&terrain, &settled), RAMP);
}

#[test]
fn a_floating_hover_draws_its_shadow_on_the_ground_below_its_body() {
    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    let hover = hover_on_ramp(&terrain, "LCRF", 80);
    assert!(has_lifted_unit_shadow(&ObjectRecord::of_test(&hover)));
    let pose = committed_unit_shadow(&terrain, &hover).unwrap();
    let (x, y) = crate::render::locomotor_visual::screen_position(&hover);
    let drop = crate::util::native_x87::adjust_for_z_standard(80);
    assert!(drop > 0);
    assert_eq!(pose.anchor, [x, y + drop as f32]);
    assert_eq!(pose.slope, 0);
}

#[test]
fn a_robot_crossing_the_shore_draws_its_height_lean_and_shadow_at_one_phase() {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    terrain.cell_mut_for_test(10, 10).unwrap().land_type =
        crate::rules::terrain_rules::LandType::Water.as_index();
    terrain.cell_mut_for_test(11, 10).unwrap().slope_type = RAMP;
    let mut robot = hover_on_ramp(&terrain, "ROBO", 80);
    robot.lifecycle.set_object_alive_for_test(true);
    robot.lifecycle.set_in_limbo_for_test(false);
    let from = DriveCoord {
        x: 10 * 256 + 232,
        y: 10 * 256 + 128,
        z: 80,
    };
    robot.position.put_location(from);
    let mut motion = UnitMotion::default();
    let band = EntityDrawBand::Ground;
    motion.begin_draw(7, Some(1.), 2.);
    let previous = on(&terrain, &robot);
    let start = VehicleGeometry::read(&previous, band, 7, None, None, Some(&motion), || true);
    motion.drawn(robot.stable_id(), start.sample.unwrap());
    motion.commit_presented();

    robot.position.put_location(DriveCoord {
        x: from.x + 64,
        z: 144,
        ..from
    });
    robot.rocking = Some(crate::sim::rocking::RockingState::default());
    robot
        .rocking
        .as_mut()
        .unwrap()
        .set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(0.5));
    let current = on(&terrain, &robot);
    motion.begin_draw(8, Some(0.25), 2.);
    let mid = VehicleGeometry::read(&current, band, 8, None, None, Some(&motion), || true);
    assert_eq!(mid.xyz, [from.x + 16, from.y, 96]);
    assert_eq!(mid.depth_xyz, mid.xyz);
    let hull = ground_pose_with_angles(
        &current,
        UnitRenderSlopeState::Stable(0),
        8,
        mid.pose.angles,
    )
    .unwrap();
    assert_eq!(hull.angles, [0.125, 0.]);
    let shadow = lifted_unit_shadow_pose(&current, &terrain, &mid, 8).unwrap();
    assert_eq!(shadow.slope, 0, "the shadow has not reached the ramp yet");
    assert_eq!(shadow.anchor[0], mid.pose.screen[0]);
    assert!(shadow.anchor[1] > mid.pose.screen[1]);
    motion.drawn(robot.stable_id(), mid.sample.unwrap());
    motion.commit_presented();
    assert_eq!(
        motion.painted_anchor(robot.stable_id()),
        Some(mid.pose.screen)
    );
    assert!(motion.intermediate_kinds().hover);
}

#[test]
fn a_falling_vehicle_draws_its_shadow_on_the_ground_below_its_body() {
    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    let mut tank = hover_on_ramp(&terrain, "MTNK", 80);
    tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    assert!(!has_lifted_unit_shadow(&ObjectRecord::of_test(&tank)));
    tank.set_falling_down_for_test(true);
    assert!(has_lifted_unit_shadow(&ObjectRecord::of_test(&tank)));
    let pose = committed_unit_shadow(&terrain, &tank).unwrap();
    let (x, y) = crate::render::locomotor_visual::screen_position(&tank);
    let drop = crate::util::native_x87::adjust_for_z_standard(80);
    assert_eq!(pose.anchor, [x, y + drop as f32]);
}

#[test]
fn a_rocking_hover_tilts_its_level_facing_matrix_through_the_ground_pose() {
    let terrain = ramp_terrain();
    let mut hover = hover_on_ramp(&terrain, "ROBO", 0);
    hover.locomotor.as_mut().unwrap().power_off();
    for (angles, tilted) in [
        ([0.005, -0.005], false),
        ([0.25, 0.], true),
        ([0., -0.5], true),
    ] {
        let mut rocking = crate::sim::rocking::RockingState::default();
        rocking.set_angles_native_for_test(angles);
        hover.rocking = Some(rocking);
        let slope = body_slope(&terrain, &hover, angles);
        let pose = ground_pose_with_angles(&ObjectRecord::of_test(&hover), slope, 0, angles);
        assert_eq!(pose.is_some(), tilted, "{angles:?}");
        assert_eq!(
            turret_images_cached(&ObjectRecord::of_test(&hover), slope),
            !tilted,
            "{angles:?}"
        );
        assert_eq!(shadow_slope(&terrain, &hover), RAMP);
        if let Some(pose) = pose {
            assert_eq!(slope, UnitRenderSlopeState::Stable(0), "{angles:?}");
            assert_eq!(pose.angles, angles);
            assert!(pose.slope_blend.is_none());
        } else {
            assert_eq!(slope, UnitRenderSlopeState::Stable(RAMP), "{angles:?}");
        }
    }
}


#[test]
fn retail_hover_types_are_the_four_amphibious_hovers() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut hovers: Vec<&str> = battle
        .rules
        .all_objects()
        .filter(|object| object.locomotor == LocomotorKind::Hover)
        .map(|object| object.id.as_str())
        .collect();
    hovers.sort_unstable();
    assert_eq!(hovers, ["LCRF", "ROBO", "SAPC", "YHVR"]);
    assert!(battle.rules.object("ROBO").unwrap().has_turret);
}
