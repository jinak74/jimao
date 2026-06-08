use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::render::sinking::SinkingWaterlines;
use crate::util::sha256::sha256_hex;

fn native_draw_entity(input: &serde_json::Value) -> crate::sim::game_entity::GameEntity {
    let xyz: [i32; 3] = std::array::from_fn(|i| input["xyz"][i].as_i64().unwrap() as i32);
    let mut entity = crate::sim::game_entity::GameEntity::test_default(
        1,
        "AEGIS",
        "Americans",
        (xyz[0] / 256) as u16,
        (xyz[1] / 256) as u16,
    );
    entity.set_category_for_test(EntityCategory::Unit);
    entity
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(xyz[0] % 256));
    entity
        .position
        .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(xyz[1] % 256));
    entity.position.set_exact_z_leptons_for_test(Some(xyz[2]));
    entity
}

fn native_camera(input: &serde_json::Value) -> [f32; 2] {

    [
        input["camera"][0].as_i64().unwrap() as f32,
        input["camera"][1].as_i64().unwrap() as f32 + TILE_HEIGHT / 2.0,
    ]
}

fn anchor_in(
    entity: &crate::sim::game_entity::GameEntity,
    camera: [f32; 2],
    viewport: [f32; 2],
    shadow_anchor: Option<[f32; 2]>,
) -> Option<[f32; 2]> {
    let record = ObjectRecord::of_test(entity);
    unit_draw_anchor(
        &record,
        record.pose.screen,
        crate::app::presentation::instances::TacticalAdmission {
            corner: camera,
            size: viewport,
        },
        [camera[0], camera[1], viewport[0], viewport[1]],
        shadow_anchor,
    )
}

#[test]
fn visible_ground_shadow_keeps_high_aircraft_in_the_draw_plan() {
    let mut entity = crate::sim::game_entity::GameEntity::test_default_of_category(
        1,
        "ORCA",
        "Americans",
        10,
        10,
        EntityCategory::Aircraft,
    );
    entity.position.set_exact_z_leptons_for_test(Some(10000));
    let camera = [-320.0, 215.0];
    let viewport = [640.0, 480.0];
    assert!(anchor_in(&entity, camera, viewport, None).is_none());
    assert!(anchor_in(&entity, camera, viewport, Some([0.0, 330.0])).is_some());
    assert!(anchor_in(&entity, [5000.0, 5000.0], viewport, Some([0.0, 330.0])).is_none());
}

#[test]
fn a_ships_rolled_hull_and_turret_turn_together_and_grapple_snaps() {
    use crate::sim::components::DriveCoord;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    let mut ship = GameEntity::test_default(8, "DEST", "Americans", 10, 10);
    ship.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
    ship.lifecycle.set_object_alive_for_test(true);
    ship.lifecycle.set_in_limbo_for_test(false);
    let from = DriveCoord::cell(10, 10, 0);
    ship.position.put_location(from);
    ship.body_facing.snap(0xe000, 0);
    ship.barrel_facing = Some(crate::sim::movement::FacingClass::new(0xf000, 0));
    let mut motion = UnitMotion::default();
    let band = EntityDrawBand::Ground;
    motion.begin_draw(12, Some(1.), 1.5);
    let previous = ObjectRecord::of_test(&ship);
    let start = VehicleGeometry::read(&previous, band, 12, None, None, Some(&motion), || true);
    motion.drawn(ship.stable_id(), start.sample.unwrap());
    motion.commit_presented();
    ship.position.put_location(DriveCoord {
        x: from.x + 128,
        ..from
    });
    ship.body_facing.snap(0x2000, 0);
    ship.barrel_facing.as_mut().unwrap().snap(0x1000, 0);
    ship.rocking = Some(crate::sim::rocking::RockingState::default());
    ship.rocking
        .as_mut()
        .unwrap()
        .set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(-0.5));
    let current = ObjectRecord::of_test(&ship);
    motion.begin_draw(13, Some(0.5), 1.5);
    let mid = VehicleGeometry::read(&current, band, 13, None, None, Some(&motion), || true);
    assert_eq!(mid.xyz, [from.x + 64, from.y, 0]);
    assert_eq!((mid.pose.body, mid.pose.turret), (0, 0));
    assert_eq!(mid.pose.angles, [-0.25, 0.]);
    motion.drawn(ship.stable_id(), mid.sample.unwrap());
    motion.commit_presented();
    assert!(motion.intermediate_kinds().ship);

    ship.position.put_location(DriveCoord {
        x: from.x + 160,
        ..from
    });
    let mut grabbed = ObjectRecord::of_test(&ship);
    grabbed.parasite_infested = true;
    motion.begin_draw(14, Some(0.), 1.5);
    let grapple = VehicleGeometry::read(&grabbed, band, 14, None, None, Some(&motion), || true);
    assert_eq!(grapple.pose, grabbed.pose);
}
