use crate::map::entities::EntityCategory;
use crate::sim::components::Position;
use std::sync::atomic::{AtomicBool, Ordering};

pub trait Placed {
    fn placed_position(&self) -> &Position;
    fn placed_category(&self) -> EntityCategory;
}

impl Placed for crate::sim::game_entity::GameEntity {
    fn placed_position(&self) -> &Position {
        &self.position
    }

    fn placed_category(&self) -> EntityCategory {
        self.category()
    }
}

static HIGH_TERRAIN_BUILDING_LIFT: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_high_terrain_building_lift(on: bool) {
    HIGH_TERRAIN_BUILDING_LIFT.store(on, Ordering::Relaxed);
}

pub(crate) fn building_terrain_correction(level: i32) -> i32 {
    if HIGH_TERRAIN_BUILDING_LIFT.load(Ordering::Relaxed) {
        jim_building_terrain_lift(level)
    } else {
        0
    }
}

fn jim_building_terrain_lift(level: i32) -> i32 {
    if !(15..=i32::from(i8::MAX)).contains(&level) {
        return 0;
    }
    level * crate::render::native_z::HEIGHT_LEVEL_PX
        - crate::util::native_x87::adjust_for_z_standard(
            level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        )
}

fn entity_terrain_correction(entity: &(impl Placed + ?Sized)) -> i32 {
    if entity.placed_category() == EntityCategory::Structure {
        building_terrain_correction(i32::from(entity.placed_position().z() as i8))
    } else {
        0
    }
}

pub fn height_lift_px(entity: &(impl Placed + ?Sized)) -> f32 {
    let z = entity.placed_position().exact_z_leptons().unwrap_or(0);

    let lift = if z == 0 {
        0
    } else {
        crate::util::native_x87::adjust_for_z_standard(z)
    };
    (lift + entity_terrain_correction(entity)) as f32
}

pub fn screen_position(entity: &(impl Placed + ?Sized)) -> (f32, f32) {
    let (sx, sy) = if entity.placed_position().exact_z_leptons().is_some() {
        z_free_screen_position(entity.placed_position())
    } else {
        ground_screen_position(entity.placed_position())
    };
    (sx, sy - height_lift_px(entity))
}

pub fn facing_step_screen_position(
    entity: &(impl Placed + ?Sized),
    facing: u16,
    distance: i32,
) -> (f32, f32) {
    let location = crate::sim::movement::ground_pose::position_world_xy(entity.placed_position());
    let [x, y] = crate::util::native_trig::facing_step_world_xy(location, facing, distance);
    let z = entity
        .placed_position()
        .exact_z_leptons()
        .unwrap_or_else(|| {
            i32::from(entity.placed_position().z() as i8)
                * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
        });
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
    (sx, sy - entity_terrain_correction(entity) as f32)
}

pub(crate) fn fly_draw_point_y(
    frame: u32,
    no_wobbles: bool,
    taking_off: bool,
    landing: bool,
    height: i32,
    landing_base: i32,
) -> i32 {
    if no_wobbles || taking_off || landing || height <= landing_base {
        return 0;
    }
    use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};

    let angle = X::mul(
        X::load_i32((frame as i32) % 20),
        X::load_f64(NativeF64Bits::from_bits(0x3fd4_1b2f_769c_f0e0)).unwrap(),
    );
    let angle = X::load_f64(X::store_f64(angle).unwrap()).unwrap();
    let sine = crate::util::retail_trig::TrigTable::embedded().sin_from_table(angle);
    let scaled = X::mul(
        sine,
        X::load_f64(NativeF64Bits::from_bits(0x3ff8_0000_0000_0000)).unwrap(),
    );
    X::ftol_i32_low_masked(X::add(scaled, X::load_f64(NativeF64Bits::HALF).unwrap()))
}

pub fn screen_lift_px(entity: &(impl Placed + ?Sized)) -> i32 {
    let native = match entity.placed_position().exact_z_leptons() {
        Some(z) => crate::util::native_x87::adjust_for_z_standard(z),
        None => crate::util::native_x87::adjust_for_z_standard(
            i32::from(entity.placed_position().z() as i8)
                * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        ),
    };
    native + entity_terrain_correction(entity)
}

pub const BUILDING_ART_LIFT_PX: f32 = crate::map::terrain::TILE_HEIGHT / 2.0;

pub fn building_art_anchor(sx: f32, sy: f32) -> (f32, f32) {
    (sx, sy - BUILDING_ART_LIFT_PX)
}

pub fn ground_screen_position(position: &crate::sim::components::Position) -> (f32, f32) {
    crate::util::lepton::lepton_to_screen(
        position.rx(),
        position.ry(),
        position.sub_x(),
        position.sub_y(),
        position.z(),
    )
}

fn z_free_screen_position(position: &crate::sim::components::Position) -> (f32, f32) {
    crate::util::lepton::lepton_to_screen(
        position.rx(),
        position.ry(),
        position.sub_x(),
        position.sub_y(),
        0,
    )
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::sim::game_entity::GameEntity;

    #[test]
    fn high_terrain_building_takes_the_native_lift_unless_lifted() {
        let mut building = GameEntity::test_default_of_category(
            1,
            "GASPYSAT",
            "Neutral",
            189,
            258,
            EntityCategory::Structure,
        );
        for (level, exact_z) in [(14, Some(1456)), (36, Some(3744)), (36, None)] {
            building.position.set_z_for_test(level);
            building.position.set_exact_z_leptons_for_test(exact_z);
            let (x, y) = screen_position(&building);
            let lift = screen_lift_px(&building);
            assert_eq!(
                lift,
                crate::util::native_x87::adjust_for_z_standard(
                    i32::from(level) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
                )
            );
            assert_eq!(
                y + lift as f32,
                z_free_screen_position(&building.position).1
            );
            let lifted = y - jim_building_terrain_lift(i32::from(level)) as f32;
            let (tile_x, tile_y) = crate::map::terrain::iso_to_screen(189, 258, level);
            assert_eq!(building_art_anchor(x, lifted), (tile_x + 30.0, tile_y));
        }
    }

    #[test]
    fn fly_draw_point_matches_original_signed_frames_and_phase_gates() {
        let ordinary = [0, 0, 1, 1, 1, 2, 1, 1, 1, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0];
        for (frame, expected) in ordinary.into_iter().enumerate() {
            assert_eq!(
                fly_draw_point_y(frame as u32, false, false, false, 60, 0),
                expected
            );
        }

        for (frame, expected) in [
            (-1, 0),
            (-5, 0),
            (-15, 1),
            (-19, 0),
            (-20, 0),
            (i32::MIN, 0),
            (i32::MIN + 1, 0),
            (i32::MAX, 1),
            (0, 0),
        ] {
            assert_eq!(
                fly_draw_point_y(frame as u32, false, false, false, 1500, 0),
                expected
            );
        }
        for (no_wobbles, takeoff, landing, height, base, expected) in [
            (true, false, false, 1500, 0, 0),
            (false, true, false, 1500, 0, 0),
            (false, false, true, 1500, 0, 0),
            (false, false, false, 0, 0, 0),
            (false, false, false, 100, 100, 0),
            (false, false, false, 99, 100, 0),
            (false, false, false, 101, 100, 2),
        ] {
            assert_eq!(
                fly_draw_point_y(5, no_wobbles, takeoff, landing, height, base),
                expected
            );
        }
    }

    #[test]
    fn the_cancelled_lift_is_the_drawn_lift() {
        let building = |exact_z: Option<i32>, level: u8| {
            let mut entity = GameEntity::test_default_of_category(
                1,
                "GAPOWR",
                "Americans",
                5,
                5,
                EntityCategory::Structure,
            );
            entity.position.set_exact_z_leptons_for_test(exact_z);
            entity.position.set_z_for_test(level);
            entity
        };
        for entity in [building(Some(52), 0), building(None, 2)] {
            let (_, drawn) = screen_position(&entity);
            let (_, z_free) = z_free_screen_position(&entity.position);
            assert_eq!(drawn + screen_lift_px(&entity) as f32, z_free);
        }
        assert_eq!(
            screen_lift_px(&building(Some(52), 0)),
            crate::util::native_x87::adjust_for_z_standard(52)
        );
    }
}
