use super::movement_bridge::{cell_transition_bridge_update, projected_on_bridge};
use super::track_process::TrackFamily;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
#[cfg(test)]
use crate::util::fixed_math::{SIM_ONE, SimFixed};
use crate::util::native_x87::{NativeF64Bits, sqrt_approx_length};

pub(super) fn publish_fresh_track_target(
    entity: &mut GameEntity,
    strength: i32,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    path_grid: Option<&PathGrid>,
    terrain_speed: &TerrainSpeedConfig,
    next_cell: (u16, u16),
    road: bool,
) {
    let Some(loco) = entity.locomotor.as_ref() else {
        return;
    };
    let speed_type = loco.speed_type();
    let below_yellow = crate::sim::pathfinding::terrain_speed::is_at_or_below_condition_yellow(
        entity.health.current(),
        strength,
        rules.general.condition_yellow,
    );
    let road_row = road.then(|| {
        rules
            .terrain_rules
            .semantics_for_land_type(1)
            .map_or(NativeF64Bits::ONE, |road| {
                road.speed_costs.native_speed_multiplier_for(speed_type)
            })
    });
    let xy = super::ground_pose::position_world_xy(&entity.position);
    let on_bridge = entity.on_bridge();

    let next_on_bridge = path_grid
        .and_then(|grid| {
            let src = grid.cell(entity.position.rx(), entity.position.ry())?;
            let dst = grid.cell(next_cell.0, next_cell.1)?;
            let deck = if dst.has_structural_bridge() {
                terrain.corrected_high_bridge_deck_level(next_cell)
            } else {
                None
            };
            Some(projected_on_bridge(
                on_bridge,
                cell_transition_bridge_update(src, dst, deck),
            ))
        })
        .unwrap_or(on_bridge);
    let requested = crate::sim::pathfinding::terrain_speed::fresh_track_speed_fraction(
        speed_type,
        (xy[0], xy[1]),
        next_cell,
        [on_bridge, next_on_bridge],
        road_row,
        terrain,
        terrain_speed,
        below_yellow,
    );
    publish_target_fraction(entity, requested);
}

fn publish_target_fraction(entity: &mut GameEntity, requested: NativeF64Bits) {
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    let Some(family) = TrackFamily::from_kind(loco.active_kind()) else {
        return;
    };
    loco.ensure_installed_track_state();
    let Some(progress) = loco.track_progress(family) else {
        return;
    };
    let selector = progress.turn_index();
    if selector < 64 {
        loco.store_track_target_fraction_native(family, requested);
    } else {

        use crate::util::native_x87::{MaskedX87Chop53 as X, MaskedX87Ordering};
        if matches!(
            X::compare(
                X::load_f64(requested),
                X::load_f64(entity.foot_speed.native_applied_fraction())
            ),
            MaskedX87Ordering::Less | MaskedX87Ordering::Greater
        ) {
            entity
                .foot_speed
                .set_speed_fraction_native_bits(requested.bits());
        }
    }
}

fn braking_distance(
    entity: &GameEntity,
    destination: Option<crate::sim::components::DriveCoord>,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) -> i32 {
    let destination =
        destination.unwrap_or(crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 });
    let structural = crate::sim::cell_rect::get_cellclass_fallback_leptons(
        terrain,
        destination.x,
        destination.y,
    )
    .bridge_flags_0x1180()
        & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
        != 0;

    let destination_z = super::ground_pose::ground_surface_z_at(
        [destination.x, destination.y],
        structural,
        terrain,
        grid,
    )
    .unwrap_or_else(|| super::ground_pose::z_at_height(0, 0, structural));
    let current = super::ground_pose::object_location(entity, terrain);
    sqrt_approx_length([
        current.z.wrapping_sub(destination_z),
        current.y.wrapping_sub(destination.y),
        current.x.wrapping_sub(destination.x),
    ])
}

pub(super) fn advance(
    entity: &mut GameEntity,
    object: Option<&ObjectType>,
    rules: &RuleSet,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) -> (i32, Option<u64>) {
    let Some(loco) = entity.locomotor.as_ref() else {
        return (0, None);
    };
    let kind = loco.active_kind();
    if !matches!(kind, LocomotorKind::Drive | LocomotorKind::Ship) {
        return (0, None);
    }
    let speed =
        super::foot_speed::adjusted_speed(entity, object, rules.general.veteran_speed, houses);
    let family = TrackFamily::from_kind(kind).unwrap();
    let destination = loco.track_destination(family);
    let selector = loco.track_progress(family).map_or(-1, |p| p.turn_index());
    let retained_target = loco.track_target_fraction_native(family);
    let prefix = super::drive_locomotion::TrackSpeedPrefix {
        accelerates: entity.mover_facts.drive_accelerates(),
        unit_passive: entity.category() == crate::map::entities::EntityCategory::Unit
            && object.is_some_and(|object| object.passive),
        selector,

        raw_type_speed: object.map_or(0, |o| {
            let speed = crate::util::fixed_math::ra2_speed_to_leptons_per_frame(o.speed);
            if family == TrackFamily::Drive {
                crate::sim::limpet::max_speed(entity, speed)
            } else {
                speed
            }
        }),
        accel: object.map_or(NativeF64Bits::POSITIVE_ZERO, |o| o.accel_factor),
        decel: object.map_or(NativeF64Bits::POSITIVE_ZERO, |o| o.decel_factor),
        slowdown_distance: object.map_or(0, |o| o.slowdown_distance),
        sinking: entity.sinking.is_active(),
        crush_slowdown: entity.foot_speed.crush_slowdown(),
    };
    if let Some(target) = retained_target {
        let step = super::drive_locomotion::track_speed_prefix(
            &prefix,
            || braking_distance(entity, destination, terrain, grid),
            target,
            entity.foot_speed.native_applied_fraction(),
        );
        if let Some(loco) = entity.locomotor.as_mut() {
            loco.store_track_target_fraction_native(family, step.target);
        }
        if let Some(fraction) = step.set_fraction {
            entity
                .foot_speed
                .set_speed_fraction_native_bits(fraction.bits());
        }
    }

    let first_car = if prefix.applies_acceleration()
        && retained_target.is_some()
        && entity.category() == crate::map::entities::EntityCategory::Unit
    {
        entity.unit_follower()
    } else {
        None
    };
    let budget = super::foot_speed::owner_current_speed_from_native_fraction(
        speed,
        entity.foot_speed.native_applied_fraction(),
        entity.phobos_speed_multiplier(),
    );
    (budget, first_car)
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::movement::locomotor::LocomotorState;

    fn entity(kind: LocomotorKind, selector: i32, target: SimFixed) -> GameEntity {
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
        entity.locomotor = Some(LocomotorState::for_test_kind(kind));
        let family = TrackFamily::from_kind(kind).unwrap();
        let loco = entity.locomotor.as_mut().unwrap();
        loco.ensure_installed_track_state();
        let mut progress = loco.track_progress(family).unwrap();
        progress.set_turn_index(selector);
        loco.store_track_progress(family, progress);
        loco.store_track_valid(family, true);
        loco.store_track_target_fraction(family, target);
        entity
    }

    fn retained(entity: &GameEntity) -> SimFixed {
        let loco = entity.locomotor.as_ref().unwrap();
        loco.track_target_fraction(TrackFamily::from_kind(loco.active_kind()).unwrap())
            .unwrap()
    }

    #[test]
    fn retained_track_reads_new_crate_factor_without_a_new_move_order() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=4\nStrength=100\n",
        ))
        .unwrap();
        let object = rules.object("MTNK").unwrap();
        for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
            let mut mover = entity(kind, 0, SIM_ONE);
            mover.mover_facts.set_drive_accelerates_for_test(false);
            assert_eq!(
                advance(
                    &mut mover,
                    Some(object),
                    &rules,
                    &Default::default(),
                    None,
                    None
                ),
                (10, None)
            );
            assert!(mover.foot_speed.accept_speed_crate(
                crate::util::native_x87::NativeF64Bits::from_bits(1.2_f64.to_bits())
            ));
            assert_eq!(
                advance(
                    &mut mover,
                    Some(object),
                    &rules,
                    &Default::default(),
                    None,
                    None
                ),
                (11, None)
            );
        }
    }

    #[test]
    fn fresh_track_speed_uses_deck_grade_over_a_ground_ramp() {
        use crate::map::bridge_facts::{BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL};
        use crate::map::resolved_terrain::test_flat_cell;

        let mut src = test_flat_cell(0, 0);
        src.level = 3;
        src.slope_type = 1;
        src.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_ANCHOR_SELF;
        src.bridge_facts.fixed_deck_level = Some(9);
        let mut deck = test_flat_cell(1, 0);
        deck.level = 5;
        deck.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        let mut raised_deck = test_flat_cell(1, 1);
        raised_deck.level = 1;
        raised_deck.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_ANCHOR_SELF;
        raised_deck.bridge_facts.fixed_deck_level = Some(10);
        let mut approach = test_flat_cell(0, 1);
        approach.level = 9;
        let terrain = ResolvedTerrainGrid::from_cells(2, 2, vec![src, deck, approach, raised_deck]);
        let grid = PathGrid::from_resolved_terrain(&terrain);

        let rules = RuleSet::from_ini(&IniFile::from_str("[Road]\nTrack=50%\n")).unwrap();
        let speed = TerrainSpeedConfig {
            tracked_uphill: NativeF64Bits::from_bits(0.75_f64.to_bits()),
            tracked_downhill: NativeF64Bits::from_bits(1.25_f64.to_bits()),
            ..Default::default()
        };
        let mut mover = entity(LocomotorKind::Drive, 0, SIM_ONE);
        let mut target = |xy, on_bridge, next, road| {
            mover.position.put_world_xy(xy);
            mover.set_on_bridge(on_bridge);
            publish_fresh_track_target(
                &mut mover,
                100,
                &rules,
                &terrain,
                Some(&grid),
                &speed,
                next,
                road,
            );
            mover
                .locomotor
                .as_ref()
                .unwrap()
                .track_target_fraction_native(TrackFamily::Drive)
                .unwrap()
        };
        let native = |value: f64| NativeF64Bits::from_bits(value.to_bits());
        let deck_xy = [200, 200];
        assert_eq!(
            target(deck_xy, true, (1, 0), false),
            native(1.0),
            "level deck"
        );
        assert_eq!(
            target(deck_xy, true, (1, 1), true),
            native(0.375),
            "uphill deck on Road"
        );
        assert_eq!(
            target(deck_xy, true, (0, 1), false),
            native(1.0),
            "level exit"
        );
        assert_eq!(
            target([128, 384], false, (0, 0), false),
            native(1.0),
            "level entry"
        );
        assert_eq!(
            target(deck_xy, false, (1, 0), false),
            native(0.75),
            "underpass grade"
        );
    }

    #[test]
    fn track_budget_reads_the_live_type_speed() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=100\nSpeed=6\nAccelerates=no\n",
        ))
        .unwrap();
        for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
            let mut mover = entity(kind, 0, SIM_ONE);
            mover.mover_facts.set_drive_accelerates_for_test(false);
            assert_eq!(
                advance(
                    &mut mover,
                    rules.object("MTNK"),
                    &rules,
                    &Default::default(),
                    None,
                    None
                ),
                (15, None)
            );
        }
    }

}
