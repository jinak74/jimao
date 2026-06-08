use super::TargetKind;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::{ground_pose, motion_query, owner_current_speed};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::launch::{LaunchSpeedProjectile, lead_aim, weapon_launch_speed};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;

pub fn led_target_coordinate(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    firer_id: u64,
    tarcom: Option<TargetKind>,
) -> ProjectileCoord {
    let target_id = match tarcom {
        None => return ProjectileCoord::new(0, 0, 0),
        Some(TargetKind::Cell(rx, ry)) => {
            let coord = ground_pose::target_get_target_coords(
                TargetKind::Cell(rx, ry),
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
            )
            .expect("Cell target coordinates are defined");
            return ProjectileCoord::new(coord.x, coord.y, coord.z);
        }
        Some(TargetKind::Entity(target_id)) => target_id,
    };

    let target_coords = ground_pose::target_get_target_coords(
        TargetKind::Entity(target_id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
    )
    .unwrap_or_else(|| {
        panic!("70BCB0 TarCom {target_id} expired without clearing firer {firer_id}")
    });
    let target_coord = ProjectileCoord::new(target_coords.x, target_coords.y, target_coords.z);

    let Some(target) = entities.get(target_id) else {
        return target_coord;
    };
    if target.category() != EntityCategory::Unit || motion_query::is_moving(target) != Some(true) {
        return target_coord;
    }

    let target_type = interner.object_type(target.type_ref(), rules);
    let target_speed =
        owner_current_speed(target, target_type, rules.general.veteran_speed, houses);
    let firer = entities
        .get(firer_id)
        .unwrap_or_else(|| panic!("70BCB0 firer {firer_id} must remain live during its query"));
    let firer_coords = ground_pose::object_get_coords(firer, terrain);
    let distance = crate::util::native_x87::object_distance(
        [firer_coords.x, firer_coords.y, firer_coords.z],
        [target_coords.x, target_coords.y, target_coords.z],
        None,
    );
    let Some(current_weapon) =
        interner
            .object_type(firer.type_ref(), rules)
            .and_then(|firer_type| {
                super::combat_weapon::current_weapon(firer, firer_type, entities, rules, interner)
            })
    else {
        return target_coord;
    };
    let projectile =
        rules
            .weapon_projectile(current_weapon)
            .map(|projectile| LaunchSpeedProjectile {
                rot: projectile.rot,
                floater: projectile.floater,
                gravity: projectile.gravity(),
            });
    lead_aim(
        target_coord,
        target.body_facing_current(binary_frame),
        distance,
        weapon_launch_speed(
            current_weapon.speed,
            projectile,
            rules.general.gravity,
            distance,
        ),
        target_speed,
    )
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;

    #[test]
    fn terrain_aim_retains_placement_height_without_mutating_the_world() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut world = crate::sim::arena_fixture::rival_arena(rules, 31);
        let firer = world
            .spawn_object("MTNK", "Americans", 8, 10, 0, rules)
            .expect("retail MTNK in the existing arena");
        world
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 10)
            .unwrap()
            .level = 2;
        assert_eq!(
            crate::sim::terrain_spawn::construct_terrain_objects(
                &mut world,
                &[crate::map::overlay::TerrainObject {
                    rx: 10,
                    ry: 10,
                    name: "TREE01".into(),
                }],
                rules,
                false,
            ),
            1
        );
        let tree = world.terrain_objects.cell_index()[&(10, 10)];
        let retained = world.terrain_objects.objects()[&tree].world_coord();
        let target = Some(TargetKind::Entity(tree));
        assert_eq!(
            led_target_coordinate(
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                &world.houses,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                firer,
                target
            ),
            retained
        );

        world
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 10)
            .unwrap()
            .level = 7;
        let before_hash = world.state_hash();
        let before_rng =
            crate::sim::world::rng_state(&world.scenario_rng, &world.main_rng, &world.mapgen_rng);
        let before_dummy = world
            .resolved_terrain
            .as_ref()
            .unwrap()
            .shared_cell_dummy()
            .snapshot();
        assert_eq!(
            led_target_coordinate(
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                &world.houses,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                firer,
                target
            ),
            retained
        );

        for requester in [None, Some(firer)] {
            let nav = crate::sim::movement::navcom::navigation_target_coordinate(
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                crate::sim::components::NavTargetRef::object(tree),
                requester,
                rules,
            )
            .expect("real Terrain navigation receiver");
            assert_eq!([nav.x, nav.y, nav.z], [retained.x, retained.y, retained.z]);
        }
        assert_eq!(world.state_hash(), before_hash);
        assert_eq!(
            crate::sim::world::rng_state(&world.scenario_rng, &world.main_rng, &world.mapgen_rng),
            before_rng
        );
        assert_eq!(
            world
                .resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .snapshot(),
            before_dummy
        );
    }
}
