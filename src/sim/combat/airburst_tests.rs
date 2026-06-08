use super::*;
use crate::sim::projectile::{ProjectileCoord, ProjectileDetonationReason};
#[cfg(not(feature = "phobos"))]
use crate::sim::rng::SimRng;
use crate::sim::world::intern_rule_type_ids;
#[cfg(not(feature = "phobos"))]
use crate::sim::world::{FrameEffects, UninitContext};
#[cfg(not(feature = "phobos"))]
use serde_json::Value;

#[cfg(not(feature = "phobos"))]
fn rules() -> RuleSet {
    rules_with("")
}

#[cfg(not(feature = "phobos"))]
fn rules_with(parent_extra: &str) -> RuleSet {

    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[VehicleTypes]\n0=SOURCE\n1=VICTIM\n\
         [SOURCE]\nStrength=100\nPrimary=PARENT_GUN\nSecondary=CHILD_GUN\nSpeed=4\n\
         [VICTIM]\nStrength=1000\nArmor=none\nSpeed=4\n\
         [PARENT_GUN]\nProjectile=PARENT_SHOT\nWarhead=QUIET\nDamage=0\nRange=10\n\
         [CHILD_GUN]\nProjectile=CHILD_SHOT\nWarhead=CHILD_WH\nDamage=37\nSpeed=73\nBright=yes\nRange=4\n\
         [PARENT_SHOT]\nAirburst=yes\nAirburstWeapon=CHILD_GUN\nCluster=2\n{parent_extra}\
         [CHILD_SHOT]\nFirersPalette=yes\n\
         [Warheads]\n0=QUIET\n1=CHILD_WH\n\
         [QUIET]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [CHILD_WH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let mut rules = RuleSet::from_ini(&ini).unwrap();

    rules.set_weapon_speed_for_test("CHILD_GUN", 73);
    rules
}

#[cfg(not(feature = "phobos"))]
fn scene(z: i32) -> (Simulation, RuleSet, u64, ProjectileDetonation) {
    scene_with(z, rules())
}

#[cfg(not(feature = "phobos"))]
fn scene_with(z: i32, rules: RuleSet) -> (Simulation, RuleSet, u64, ProjectileDetonation) {
    let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut world.interner, &rules);
    world.resolve_type_handles(&rules);
    world.session.set_binary_frame_for_test(100);
    let source = world
        .spawn_object("SOURCE", "Americans", 6, 20, 0, &rules)
        .unwrap();
    let wh = world.interner.intern("QUIET");
    let kind = world.interner.intern("PARENT_SHOT");
    let payload = ProjectilePayload::new(0, wh, Some(kind), true).with_damage_multiplier(768);
    let target = ProjectileTarget::Cell { rx: 10, ry: 20 };
    let parent = world.construct_projectile(source, target, payload, &rules);
    world
        .projectiles
        .get_mut(parent)
        .unwrap()
        .set_position_for_test(ProjectileCoord::new(2688, 5248, z));
    let request = ProjectileDetonation {
        projectile_id: parent,
        source_id: source,
        target,
        impact: ProjectileCoord::new(2699, 5259, z + 10),
        payload,
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    (world, rules, source, request)
}

#[cfg(not(feature = "phobos"))]
fn detonate(world: &mut Simulation, rules: &RuleSet, request: ProjectileDetonation) {
    let mut run = crate::sim::combat::world_receiver::ReceiverRun::default();
    crate::sim::combat::world_receiver::commit_projectiles(
        world,
        &mut run,
        &[request],
        rules,
        None,
    );
    run.finish();
}

#[test]
#[cfg(not(feature = "phobos"))]
fn stock_airburst_children_reach_shared_damage_and_expire() {
    let (mut world, rules, _source, request) = scene(0);
    let victim = world
        .spawn_object("VICTIM", "Russians", 10, 20, 0, &rules)
        .unwrap();
    let before = world
        .substrate
        .entities
        .get(victim)
        .unwrap()
        .health
        .current();
    detonate(&mut world, &rules, request);
    let first = world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != request.projectile_id)
        .map(|(id, _)| *id)
        .min()
        .unwrap();
    world.retire_non_entity_object(request.projectile_id, UninitContext::new(&rules));
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        for frame in 101..106 {
            world.session.set_binary_frame_for_test(frame);
            world.visit_combat_tail(first, &rules, None, &mut FrameEffects::default());
            world.flush_pending_delete();
        }
    });
    assert!(
        visits
            .iter()
            .any(|visit| visit["warhead"] == "CHILD_WH" && visit["damage"] == 37),
        "actual area entries: {:?}; remaining Bullets: {}",
        visits
            .iter()
            .map(|visit| (
                &visit["frame"],
                &visit["coord"],
                &visit["warhead"],
                &visit["damage"]
            ))
            .collect::<Vec<_>>(),
        world.projectiles.iter().count(),
    );
    assert!(
        world
            .substrate
            .entities
            .get(victim)
            .unwrap()
            .health
            .current()
            < before
    );
    assert!(world.projectiles.is_empty());
}

#[test]
#[cfg(not(feature = "phobos"))]
fn stock_airburst_reads_live_source_and_requires_a_represented_parent() {
    let (mut world, rules, source, request) = scene(600);

    world.notify_pointer_expired(source, UninitContext::new(&rules));
    detonate(&mut world, &rules, request);
    let children: Vec<_> = world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != request.projectile_id)
        .collect();
    assert_eq!(children.len(), 9);
    assert!(
        children
            .iter()
            .all(|(_, child)| child.source_id() == 0 && child.firer_house().is_none())
    );
    let before = world.projectiles.iter().count();
    let rng = world.scenario_rng.native_state_hex();
    emit(
        &mut world,
        &rules,
        &ProjectileDetonation {
            projectile_id: u64::MAX,
            ..request
        },
    );
    assert_eq!(world.projectiles.iter().count(), before);
    assert_eq!(world.scenario_rng.native_state_hex(), rng);
}

#[cfg(not(feature = "phobos"))]
fn children(world: &Simulation, parent: u64) -> Vec<&crate::sim::projectile::Projectile> {
    let mut children: Vec<_> = world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != parent)
        .collect();
    children.sort_by_key(|(id, _)| **id);
    children.into_iter().map(|(_, child)| child).collect()
}

#[test]
#[cfg(not(feature = "phobos"))]
fn ares_airburst_sends_one_child_to_each_cell_within_the_spread() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut world, rules, source, request) = scene(600);
    let mut expected_rng = world.scenario_rng.clone();
    for _ in 0..9 {
        expected_rng.next_range_i32_inclusive(0, 31);
    }
    detonate(&mut world, &rules, request);
    let children = children(&world, request.projectile_id);
    let cells: Vec<_> = [(9, 19), (10, 19), (11, 19), (9, 20), (10, 20), (11, 20)]
        .into_iter()
        .chain([(9, 21), (10, 21), (11, 21)])
        .map(|(rx, ry)| ProjectileTarget::Cell { rx, ry })
        .collect();
    assert_eq!(
        children
            .iter()
            .map(|child| child.target())
            .collect::<Vec<_>>(),
        cells
    );
    for child in &children {
        assert_eq!(child.source_id(), source);
        assert_eq!(child.payload().base_damage, 37);
        assert!(child.payload().bright(), "CreateBullet passes Bright=");
        let origin = child.launch_origin();
        assert_eq!([origin.x, origin.y, origin.z], [2688, 5248, 600]);
    }
    assert_eq!(
        world.scenario_rng.native_state_hex(),
        expected_rng.native_state_hex()
    );
}

#[test]
#[cfg(not(feature = "phobos"))]
fn ares_splits_send_cluster_children_to_nearby_technos_or_random_cells() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut world, rules, source, request) = scene_with(600, rules_with("Splits=yes\n"));
    detonate(&mut world, &rules, request);
    let children = children(&world, request.projectile_id);
    assert_eq!(children.len(), 2);
    for child in &children {
        match child.target() {
            ProjectileTarget::Entity(id) => assert_eq!(id, source),
            ProjectileTarget::Cell { rx, ry } => {
                assert!(
                    (7..=13).contains(&rx) && (17..=23).contains(&ry),
                    "{rx},{ry}"
                );
            }
            other => panic!("unexpected split target {other:?}"),
        }
    }
}
