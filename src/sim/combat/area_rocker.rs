use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::map::bridge_topology::ListLayer;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rocking::{RockerImpulse, apply_rocker_impulse};
#[cfg(all(test, tests_sim_combat_a_c))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Ordering, sqrt_approx_f32,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct AreaRockerInput {
    pub impact: ProjectileCoord,
    pub cell: (u16, u16),
    pub damage: i32,
    pub source_id: u64,
    pub list_layer: ListLayer,
}

fn force(damage: i32) -> NativeF64Bits {
    let scaled = X::mul(
        X::load_i32(damage),
        X::load_f64(NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b)).unwrap(),
    );
    let cap = NativeF64Bits::from_bits(0x4010_0000_0000_0000);
    if X::compare(scaled, X::load_f64(cap).unwrap()) == X87Ordering::Less {
        X::store_f64(scaled).expect("finite area rocker force")
    } else {
        cap
    }
}

fn center_point(position: [i32; 3], source: [i32; 3]) -> [i32; 3] {
    let delta = std::array::from_fn::<_, 3, _>(|axis| {
        X::store_f32(X::load_i32(source[axis].wrapping_sub(position[axis])))
            .expect("finite area rocker component")
    });
    let [x, y, z] = delta.map(|word| X::load_f32(word).unwrap());
    let squared = X::add(X::add(X::mul(x, x), X::mul(y, y)), X::mul(z, z));

    let squared = X::load_f64(X::store_f64(squared).unwrap()).unwrap();
    let distance = X::load_f32(sqrt_approx_f32(squared).unwrap()).unwrap();
    let zero = X::compare(distance, X::load_i32(0)) == X87Ordering::Equal;
    std::array::from_fn(|axis| {
        let component = X::load_f32(delta[axis]).unwrap();
        let normalized = if zero {
            delta[axis]
        } else {
            X::store_f32(X::div(component, distance).unwrap()).unwrap()
        };
        let scaled = X::store_f32(X::mul(
            X::load_f32(normalized).unwrap(),
            X::load_f32(NativeF32Bits::from_bits(0x4120_0000)).unwrap(),
        ))
        .unwrap();
        position[axis].wrapping_add(X::ftol_i32_low_masked(X::load_f32(scaled).unwrap()))
    })
}

pub(super) fn apply(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &RuleSet,
    warhead: &WarheadType,
    input: AreaRockerInput,
) {
    let force = force(input.damage);
    if !warhead.rocker
        || X::compare(
            X::load_f64(force).unwrap(),
            X::load_f64(NativeF64Bits::from_bits(0x3fd3_3333_3333_3333)).unwrap(),
        ) != X87Ordering::Greater
    {
        return;
    }
    let force = X::store_f32(X::load_f64(force).unwrap()).unwrap();
    let layer = match input.list_layer {
        ListLayer::Ground => MovementLayer::Ground,
        ListLayer::Bridge => MovementLayer::Bridge,
    };

    let center = (
        i32::from(input.cell.0 as i16),
        i32::from(input.cell.1 as i16),
    );
    let Some(terrain) = resolved_terrain else {
        let dummy = effective_shared_cell_dummy(None, shared_cell_dummy);
        for x in center.0 - 3..=center.0 + 3 {
            for y in center.1 - 3..=center.1 + 3 {
                dummy.stamp_coord(x as i16 as i32, y as i16 as i32);
            }
        }
        return;
    };
    let query = NativeCellQuery::canonical(terrain);
    let mut blast_source = None;
    for x in center.0 - 3..=center.0 + 3 {
        for y in center.1 - 3..=center.1 + 3 {
            let cell = query.lookup((x as i16, y as i16));
            if cell == NativeCellIdentity::Dummy {
                continue;
            }
            let (rx, ry) = query.coord(cell);
            let cell = (rx as u16, ry as u16);
            let mut current = occupancy
                .get(cell.0, cell.1)
                .and_then(|list| list.first_on_layer(layer));
            while let Some(id) = current {

                let request = entities.get(id).and_then(|entity| {
                    let handle = interner.type_handle(entity.type_ref(), rules)?;
                    let object = rules.object_by_handle(handle);
                    let location = ground_pose::object_location(entity, resolved_terrain);
                    let position = [location.x, location.y, location.z];
                    let origin = if (x, y) == center && input.source_id != RAD_NO_ATTACKER {
                        let source = if let Some(source) = blast_source {
                            source
                        } else {
                            let source = entities
                                .get(input.source_id)
                                .map(|source| {
                                    let p = ground_pose::object_location(source, resolved_terrain);
                                    [p.x, p.y, p.z]
                                })
                                .expect(
                                    "AreaDamage source remains represented until deferred destruction",
                                );
                            blast_source = Some(source);
                            source
                        };
                        center_point(position, source)
                    } else {
                        if warhead.cell_spread_f64.partial_cmp(&0.0)
                            != Some(std::cmp::Ordering::Greater)
                        {
                            return None;
                        }
                        [input.impact.x, input.impact.y, input.impact.z]
                    };
                    Some(RockerImpulse {
                        position,
                        origin,
                        body_facing: entity.body_facing_current(binary_frame),
                        force,
                        weight: object.weight,
                        no_dampen: false,
                        has_loaded_voxel: rules.object_has_loaded_voxel(handle),
                    })
                });
                if let Some(request) = request {
                    #[cfg(any(test, feature = "test-support"))]
                    let before = words(&*entities, id);
                    apply_rocker_impulse(&mut entities.get_mut(id).unwrap().rocking, request);
                    #[cfg(any(test, feature = "test-support"))]
                    CALLS.with_borrow_mut(|capture| {
                        let Some(calls) = capture.as_mut() else {
                            return;
                        };
                        calls.push(ObservedCall {
                            id,
                            point: request.origin,
                            force: request.force.bits(),
                            before,
                            after: words(&*entities, id),
                        })
                    });
                }

                current = occupancy
                    .get(cell.0, cell.1)
                    .and_then(|list| list.next_on_layer(layer, id));
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
struct ObservedCall {
    id: u64,
    point: [i32; 3],
    force: u32,
    before: [u32; 4],
    after: [u32; 4],
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static CALLS: std::cell::RefCell<Option<Vec<ObservedCall>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn words(entities: &EntityStore, id: u64) -> [u32; 4] {
    entities
        .get(id)
        .unwrap()
        .rocking
        .as_ref()
        .map_or([0; 4], |state| state.native_bits())
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;
    use crate::sim::components::DriveCoord;
    use crate::sim::rng::SimRng;
    use serde_json::{Value, json};

    fn xyz(value: &Value) -> [i32; 3] {
        std::array::from_fn(|axis| value[axis].as_i64().unwrap() as i32)
    }

    fn scene() -> Option<(RuleSet, Simulation)> {
        let mut rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
        let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
        let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 64);
        crate::sim::world::intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        Some((rules, world))
    }

    fn blast(layer: ListLayer) -> AreaRockerInput {
        AreaRockerInput {
            impact: ProjectileCoord::new(2688, 5248, 0),
            cell: (10, 20),
            damage: 400,
            source_id: RAD_NO_ATTACKER,
            list_layer: layer,
        }
    }

    #[test]
    fn area_rocker_scans_all_radius_three_corners_and_keeps_shared_model_gate() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let mut corners = Vec::new();
        for (x, y) in [(7, 17), (7, 23), (13, 17), (13, 23)] {
            corners.push(
                world
                    .spawn_object("MTNK", "Americans", x, y, 0, &rules)
                    .unwrap(),
            );
        }
        let outside = world
            .spawn_object("MTNK", "Americans", 6, 20, 0, &rules)
            .unwrap();
        let infantry = world
            .spawn_object("E1", "Americans", 9, 20, 0, &rules)
            .unwrap();
        assert!(!rules.object_has_loaded_voxel(rules.type_handle("E1").unwrap()));
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            blast(ListLayer::Ground),
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![corners[0], corners[1], infantry, corners[2], corners[3]]
        );
        for id in corners {
            assert!(
                words(&world.substrate.entities, id)[2..]
                    .iter()
                    .any(|bits| bits & 0x7fff_ffff != 0)
            );
        }
        assert!(
            world
                .substrate
                .entities
                .get(outside)
                .unwrap()
                .rocking
                .is_none()
        );
        assert!(
            world
                .substrate
                .entities
                .get(infantry)
                .unwrap()
                .rocking
                .is_none()
        );
    }

    #[test]
    fn area_rocker_uses_frozen_layer_and_live_post_removal_membership() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let lower = world
            .spawn_object("MTNK", "Americans", 11, 20, 0, &rules)
            .unwrap();
        let upper = world
            .spawn_object("MTNK", "Americans", 12, 20, 0, &rules)
            .unwrap();
        world.remove_entity_occupancy(upper);
        world
            .substrate
            .entities
            .get_mut(upper)
            .unwrap()
            .set_on_bridge(true);
        assert!(world.mark_entity_put(upper, crate::sim::world::UninitContext::new(&rules)));
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            blast(ListLayer::Bridge),
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![upper]
        );
        assert!(
            world
                .substrate
                .entities
                .get(lower)
                .unwrap()
                .rocking
                .is_none()
        );

        let older = world
            .spawn_object("E1", "Americans", 9, 20, 0, &rules)
            .unwrap();
        let head = world
            .spawn_object("E1", "Americans", 9, 20, 0, &rules)
            .unwrap();
        assert_eq!(
            world
                .substrate
                .occupancy
                .get(9, 20)
                .unwrap()
                .first_on_layer(MovementLayer::Ground),
            Some(head)
        );

        world.uninit_with_rules(head, &rules);
        assert!(world.substrate.entities.contains(head));
        assert_eq!(
            world
                .substrate
                .occupancy
                .get(9, 20)
                .unwrap()
                .first_on_layer(MovementLayer::Ground),
            Some(older)
        );
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            blast(ListLayer::Ground),
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![older, lower]
        );
    }

    #[test]
    fn area_rocker_keeps_fixed_stride_aliases_outside_playable_coordinates() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let target = world
            .spawn_object("MTNK", "Americans", 12, 19, 0, &rules)
            .unwrap();

        let mut input = blast(ListLayer::Ground);
        input.cell = ((-500_i16) as u16, 20);
        input.impact = ProjectileCoord::new(-500 * 256 - 128, 20 * 256 + 128, 0);
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            input,
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![target]
        );

        assert!(
            world
                .substrate
                .entities
                .get(target)
                .unwrap()
                .rocking
                .is_none()
        );
    }
}
