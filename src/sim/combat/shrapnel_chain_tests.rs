use super::{
    CombatEmit, TargetKind, build_attacker_snapshot, combat_weapon, world_fire, world_receiver,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::{ProjectileDetonation, ProjectileDetonationReason, ProjectileTarget};
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use crate::sim::world::{FrameEffects, LifecycleOutput, LifecycleTestEvent, Simulation};

struct PrismScene {
    world: Simulation,
    rules: RuleSet,
    source: u64,
    victim: u64,
    neighbor: u64,
}

impl PrismScene {
    fn new(truck: bool, elite: bool) -> Option<Self> {
        Self::at(truck, elite, 7)
    }

    fn at(truck: bool, elite: bool, source_rx: u16) -> Option<Self> {
        let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;

        for name in ["CometFragment", "SuperCometFragment"] {
            let weapon = rules.weapon(name).unwrap();
            assert_eq!(weapon.rad_level, 0);
            assert!(
                !rules
                    .projectile(weapon.projectile.as_deref().unwrap())
                    .unwrap()
                    .flak_scatter
            );
        }
        let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
        intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        let source = world
            .spawn_object("SREF", "Americans", source_rx, 16, 64, &rules)
            .unwrap();
        let victim = world
            .spawn_object(
                if truck { "DTRUCK" } else { "MTNK" },
                "Russians",
                16,
                16,
                0,
                &rules,
            )
            .unwrap();
        let neighbor = world
            .spawn_object("E1", "Russians", 17, 16, 0, &rules)
            .unwrap();
        world
            .spawn_object("E1", "Russians", 16, 17, 0, &rules)
            .unwrap();
        if truck {
            world
                .substrate
                .entities
                .get_mut(victim)
                .unwrap()
                .health
                .set_for_test(1);
        }
        if elite {
            world
                .substrate
                .entities
                .get_mut(source)
                .unwrap()
                .veterancy
                .set_elite();
        }
        world
            .assign_target_represented(
                source,
                Some(TargetKind::Entity(victim)),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        Some(Self {
            world,
            rules,
            source,
            victim,
            neighbor,
        })
    }

    fn launch(&mut self) -> u64 {
        self.launch_from(self.source, TargetKind::Entity(self.victim))
    }

    fn launch_from(&mut self, source: u64, target: TargetKind) -> u64 {
        self.world.session.set_binary_frame_for_test(100);
        let (target_coords, target_type_ref) = match target {
            TargetKind::Entity(id) => {
                let target = self.world.substrate.entities.get(id).unwrap();
                (
                    (
                        target.position.rx(),
                        target.position.ry(),
                        target.position.sub_x(),
                        target.position.sub_y(),
                    ),
                    target.type_ref(),
                )
            }
            TargetKind::Cell(rx, ry) => (
                (
                    rx,
                    ry,
                    crate::util::fixed_math::SimFixed::from_num(128),
                    crate::util::fixed_math::SimFixed::from_num(128),
                ),
                self.world.interner.intern(""),
            ),
        };
        let actor = self.world.substrate.entities.get(source).unwrap();
        let object = self
            .world
            .interner
            .object_type(actor.type_ref(), &self.rules)
            .unwrap();
        let selected = combat_weapon::resolve_weapon_index(
            &self.rules,
            actor,
            object,
            0,
            &self.world.substrate.entities,
            &self.world.interner,
        )
        .unwrap();
        let shot = world_fire::AdmittedFire {
            snap: build_attacker_snapshot(actor, target, None),
            obj: object,
            selected,
            target_coords,
            target_type_ref,
            is_garrison: false,
        };
        world_fire::emit_admitted_fire(
            &mut self.world,
            &self.rules,
            shot,
            100,
            &mut CombatEmit::default(),
            None,
            &mut FrameEffects::default(),
        )
        .expect("retail Comet launch")
    }

    fn admit_tree(&mut self, rx: u16, ry: u16) -> u64 {
        assert_eq!(
            crate::sim::terrain_spawn::construct_terrain_objects(
                &mut self.world,
                &[crate::map::overlay::TerrainObject {
                    rx,
                    ry,
                    name: "TREE01".into()
                }],
                &self.rules,
                false,
            ),
            1
        );
        self.world.terrain_objects.cell_index()[&(rx, ry)]
    }

    fn detonate(&mut self, parent: u64) {
        let bullet = self.world.projectiles.get(parent).unwrap();
        let impact = ProjectileDetonation {
            projectile_id: parent,
            source_id: bullet.source_id(),
            target: bullet.target(),
            impact: bullet.position(),
            payload: bullet.payload(),
            reason: ProjectileDetonationReason::ReachedTarget,
        };
        let mut run = world_receiver::ReceiverRun::default();
        world_receiver::commit_projectiles(&mut self.world, &mut run, &[impact], &self.rules, None);
        run.finish();
    }
}

#[test]
fn retail_comet_selects_a_terrain_head_and_copies_its_bounce_beam() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };

    let tree_id = scene.admit_tree(17, 15);
    let tree = &scene.world.terrain_objects.objects()[&tree_id];
    let tree_coord = tree.world_coord();
    let tree_health = tree.health();
    assert!(tree.is_live() && !tree.in_logic_vector());
    assert_eq!(tree_health, 200, "retail TREE01 uses TreeStrength");
    assert_eq!(
        scene
            .world
            .substrate
            .occupancy
            .cell_objects(
                17,
                15,
                crate::sim::movement::locomotor::MovementLayer::Ground,
                Some(tree_id),
            )
            .next(),
        Some(crate::sim::occupancy::CellObjectMember::Terrain(tree_id))
    );
    assert!(!scene.rules.warhead("CometWH").unwrap().wood);

    let parent = scene.launch();
    let origin = scene.world.projectiles.get(parent).unwrap().position();
    scene.world.lifecycle_outputs.clear_for_test();
    scene.detonate(parent);
    let mut children: Vec<_> = scene
        .world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != parent)
        .map(|(_, child)| child)
        .collect();
    children.sort_by_key(|child| child.id());
    assert_eq!(
        children.len(),
        5,
        "the tree consumes one ordinary child slot"
    );
    assert_eq!(
        children[0].launch_target(),
        tree_coord,
        "first ring head must retain Terrain identity through child Fire"
    );
    assert_eq!(children[0].target(), ProjectileTarget::Terrain(tree_id));
    assert_eq!(
        children[0].position(),
        tree_coord,
        "stock Inviso child is placed at Terrain +58"
    );
    let beams: Vec<_> = scene
        .world
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            LifecycleOutput::LaserCreated(birth) => Some(birth),
            _ => None,
        })
        .collect();
    assert_eq!(beams.len(), 5);
    assert_eq!(beams[0].from, origin);
    assert_eq!(beams[0].to, tree_coord, "first beam copies Terrain +A4");
    assert_eq!(
        scene.world.terrain_objects.objects()[&tree_id].health(),
        tree_health,
        "CometWH Wood=false does not damage the tree"
    );
}

#[test]
fn retail_comet_terrain_child_keeps_construction_height_through_first_logic() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };
    scene
        .world
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(17, 15)
        .unwrap()
        .level = 6;
    let tree_id = scene.admit_tree(17, 15);
    let tree_coord = scene.world.terrain_objects.objects()[&tree_id].world_coord();
    assert_eq!(tree_coord.z, 624, "native Terrain construction on level6");
    scene
        .world
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(17, 15)
        .unwrap()
        .level = 0;
    let parent = scene.launch();
    scene.detonate(parent);
    let child = scene
        .world
        .projectiles
        .iter()
        .find(|(_, p)| p.target() == ProjectileTarget::Terrain(tree_id))
        .map(|(&id, p)| (id, p.position(), p.launch_target()))
        .unwrap();
    assert_eq!((child.1, child.2), (tree_coord, tree_coord));
    assert_eq!(
        super::fire_coord::effect_target_coordinate(
            &scene.world.substrate.entities,
            &scene.world.interner,
            &scene.world.terrain_objects,
            scene.world.resolved_terrain.as_ref(),
            &scene.world.shared_cell_dummy,
            &scene.rules,
            ProjectileTarget::Terrain(tree_id)
        ),
        Some(tree_coord)
    );
    let session = &mut *scene.world.session;
    session.set_binary_frame_for_test(session.binary_frame() + 1);
    scene
        .world
        .visit_combat_tail(child.0, &scene.rules, None, &mut FrameEffects::default());
    scene.world.flush_pending_delete();

    let advanced = scene.world.projectiles.get(child.0).unwrap();
    assert_eq!(advanced.target(), ProjectileTarget::Terrain(tree_id));
    assert_eq!(advanced.launch_target(), tree_coord);
    assert_eq!(
        advanced.position(),
        crate::sim::projectile::ProjectileCoord::new(
            tree_coord.x,
            tree_coord.y,
            tree_coord.z - scene.rules.general.gravity
        )
    );
    assert_eq!(
        scene.world.terrain_objects.objects()[&tree_id].health(),
        200
    );
    assert_eq!(
        scene.world.terrain_objects.objects()[&tree_id].world_coord(),
        tree_coord
    );
}

#[test]
fn retail_elite_comet_terrain_child_recurses_from_its_tree_on_first_logic() {
    let Some(mut scene) = PrismScene::new(false, true) else {
        return;
    };
    let tree_id = scene.admit_tree(17, 15);
    let tree_coord = scene.world.terrain_objects.objects()[&tree_id].world_coord();
    let parent = scene.launch();
    scene.detonate(parent);
    let child = scene
        .world
        .projectiles
        .iter()
        .find(|(_, p)| p.target() == ProjectileTarget::Terrain(tree_id))
        .map(|(&id, p)| {
            assert_eq!(
                scene
                    .world
                    .interner
                    .resolve(p.payload().projectile_type().unwrap()),
                "SuperSmallCometP"
            );
            id
        })
        .unwrap();
    scene.world.lifecycle_outputs.clear_for_test();
    let session = &mut *scene.world.session;
    session.set_binary_frame_for_test(session.binary_frame() + 1);
    scene
        .world
        .visit_combat_tail(child, &scene.rules, None, &mut FrameEffects::default());
    assert!(
        scene.world.lifecycle_outputs.iter().any(|output| matches!(
            output, LifecycleOutput::LaserCreated(beam) if beam.from == tree_coord
        )),
        "the tree admits its own elite child detonation and ordinary fragment beams"
    );
    assert_eq!(
        scene.world.terrain_objects.objects()[&tree_id].health(),
        200
    );
}

#[test]
fn retiring_prism_source_preserves_live_terrain_targets_and_copied_beams() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };
    let tree_id = scene.admit_tree(17, 15);
    let parent = scene.launch();
    scene.detonate(parent);
    let child = scene
        .world
        .projectiles
        .iter()
        .find(|(_, p)| p.target() == ProjectileTarget::Terrain(tree_id))
        .map(|(&id, _)| id)
        .unwrap();
    let beam_count = scene
        .world
        .lifecycle_outputs
        .iter()
        .filter(|e| matches!(e, LifecycleOutput::LaserCreated(_)))
        .count();
    scene.world.uninit_with_rules(scene.source, &scene.rules);
    let child = scene.world.projectiles.get(child).unwrap();
    assert_eq!(child.source_id(), super::RAD_NO_ATTACKER);
    assert_eq!(child.target(), ProjectileTarget::Terrain(tree_id));
    assert_eq!(
        scene
            .world
            .lifecycle_outputs
            .iter()
            .filter(|e| matches!(e, LifecycleOutput::LaserCreated(_)))
            .count(),
        beam_count
    );
    assert!(scene.world.terrain_objects.objects()[&tree_id].is_live());
}

#[test]
fn stock_shock_repairs_the_live_prism_terrain_child_before_limbo() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };
    let tree_id = scene.admit_tree(17, 15);
    let tree_coord = scene.world.terrain_objects.objects()[&tree_id].world_coord();
    let shock_source = scene
        .world
        .spawn_object("SHK", "Americans", 14, 15, 0, &scene.rules)
        .unwrap();
    let spacer_source = scene
        .world
        .spawn_object("E1", "Americans", 14, 14, 0, &scene.rules)
        .unwrap();
    let shock = scene.rules.weapon("ElectricBolt").unwrap();
    assert_eq!(shock.damage, 50);
    assert_eq!(shock.warhead.as_deref(), Some("Shock"));
    let warhead = scene.rules.warhead("Shock").unwrap();
    assert!(warhead.wood);
    let warhead_ref = scene.world.interner.intern("Shock");
    let owner = scene
        .world
        .substrate
        .entities
        .get(shock_source)
        .unwrap()
        .owner();

    for _ in 0..7 {
        world_receiver::apply_area_damage(
            &mut scene.world,
            &scene.rules,
            None,
            tree_coord,
            shock.damage,
            warhead,
            true,
            (shock_source, Some(owner), warhead_ref),
            &mut FrameEffects::default(),
        );
    }
    assert_eq!(scene.world.terrain_objects.objects()[&tree_id].health(), 25);

    let parent = scene.launch();
    let spacer = scene.launch_from(spacer_source, TargetKind::Cell(2, 2));
    let shock = scene.launch_from(shock_source, TargetKind::Cell(17, 15));
    let position = |id| {
        scene
            .world
            .substrate
            .logic
            .as_slice()
            .iter()
            .position(|entry| *entry == id)
            .unwrap()
    };
    assert!(position(parent) < position(spacer) && position(spacer) < position(shock));
    scene.world.clear_lifecycle_test_events_for_test();
    let session = &mut *scene.world.session;
    session.set_binary_frame_for_test(session.binary_frame() + 1);
    scene
        .world
        .visit_combat_tail(parent, &scene.rules, None, &mut FrameEffects::default());

    assert!(scene.world.substrate.logic.as_slice().contains(&spacer));
    assert!(!scene.world.substrate.logic.as_slice().contains(&parent));
    assert!(!scene.world.substrate.logic.as_slice().contains(&shock));
    let events = scene.world.lifecycle_test_events_for_test();

    let child = events
        .iter()
        .find_map(|event| match event {
            LifecycleTestEvent::ProjectilePointerExpiredVisited {
                expired_id,
                projectile_id,
                source_id,
                target: ProjectileTarget::Cell { rx: 17, ry: 15 },
                ..
            } if *expired_id == tree_id && *source_id == scene.source => Some(*projectile_id),
            _ => None,
        })
        .expect("a live Prism child receives the Terrain expiry callback");
    let boundary = events.iter().position(|event| matches!(event,
        LifecycleTestEvent::TerrainExpiryBoundary { stable_id, indexed: true, in_logic: false, live: true, .. }
        if *stable_id == tree_id)).expect("expiry begins while static Terrain is indexed outside Logic");
    let repaired = events.iter().position(|event| matches!(event,
        LifecycleTestEvent::ProjectilePointerExpiredVisited { expired_id, projectile_id, expired_resolvable: true, target: ProjectileTarget::Cell { rx: 17, ry: 15 }, .. }
        if *expired_id == tree_id && *projectile_id == child)).expect("live observer repairs before Limbo");
    assert!(boundary < repaired);
    assert_eq!(events.iter().filter(|event| matches!(event,
        LifecycleTestEvent::TerrainExpiryBoundary { stable_id, indexed: true, in_logic: false, live: true, .. }
        if *stable_id == tree_id)).count(), 4);
    assert!(
        !scene
            .world
            .terrain_objects
            .cell_index()
            .contains_key(&(17, 15))
    );
    assert!(!scene.world.terrain_objects.objects()[&tree_id].in_logic_vector());
    assert!(!scene.world.terrain_objects.objects()[&tree_id].is_live());

    scene.world.flush_pending_delete();
    assert!(!scene.world.terrain_objects.objects().contains_key(&tree_id));
    if let Some(child) = scene.world.projectiles.get(child) {
        assert_eq!(
            child.target(),
            ProjectileTarget::Cell { rx: 17, ry: 15 },
            "a surviving repaired observer remains a Cell through deferred deletion"
        );
    }
}

#[test]
fn allied_head_hides_terrain_until_that_head_leaves_the_cell() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };
    let allied = scene
        .world
        .spawn_object("E1", "Americans", 17, 15, 0, &scene.rules)
        .unwrap();
    let tree_id = scene.admit_tree(17, 15);
    let parent = scene.launch();
    scene.detonate(parent);
    assert!(
        !scene
            .world
            .projectiles
            .iter()
            .any(|(_, child)| child.target() == ProjectileTarget::Terrain(tree_id)),
        "native head-only selection must not scan past an allied mobile object"
    );
    scene.world.uninit_with_rules(allied, &scene.rules);
    let parent = scene.launch();
    scene.detonate(parent);
    assert!(
        scene
            .world
            .projectiles
            .iter()
            .any(|(_, child)| child.target() == ProjectileTarget::Terrain(tree_id))
    );
}

#[test]
fn retail_comet_creates_each_bounce_beam_at_the_live_child_birth() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };
    let parent = scene.launch();
    let origin = scene.world.projectiles.get(parent).unwrap().position();
    scene.world.lifecycle_outputs.clear_for_test();
    scene.detonate(parent);
    let beams: Vec<_> = scene
        .world
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            LifecycleOutput::LaserCreated(birth) => Some(birth),
            _ => None,
        })
        .collect();
    assert_eq!(
        beams.len(),
        5,
        "normal Comet creates five visible bounce beams"
    );
    assert_eq!(
        scene.world.projectiles.len(),
        6,
        "children are live before the detonation receiver returns"
    );
    for beam in beams {
        assert_eq!(beam.from, origin);
        assert_eq!(beam.width, 1);
        assert!(!beam.supported);
        assert_eq!(beam.duration, 15);
    }
}

#[test]
fn stock_truck_death_notifies_a_child_selected_before_parent_damage() {
    let Some(mut scene) = PrismScene::new(true, false) else {
        return;
    };
    let parent = scene.launch();
    scene.world.clear_lifecycle_test_events_for_test();
    scene.detonate(parent);
    assert!(
        !scene
            .world
            .substrate
            .entities
            .get(scene.neighbor)
            .unwrap()
            .lifecycle
            .object_alive(),
        "stock Demobomb callback kills the selected ring neighbor"
    );
    assert!(scene.world.lifecycle_test_events_for_test().iter().any(|event| matches!(event,
        LifecycleTestEvent::ProjectilePointerExpiredVisited { expired_id, projectile_id, projectile_resolvable: true, target: ProjectileTarget::Cell { rx: 17, ry: 16 }, .. }
            if *expired_id == scene.neighbor && *projectile_id != parent
    )), "an already-registered child receives the target's native expiry callback");
}

fn native_coord(value: &serde_json::Value) -> crate::sim::projectile::ProjectileCoord {
    crate::sim::projectile::ProjectileCoord::new(
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
        value[2].as_i64().unwrap() as i32,
    )
}

#[test]
fn building_bounce_places_child_at_get_coords_and_beam_at_target_offset() {
    let Some(mut scene) = PrismScene::new(false, false) else {
        return;
    };
    let terrain = scene.world.resolved_terrain.take();
    let yard = scene
        .world
        .spawn_object("GAYARD", "Russians", 18, 15, 0, &scene.rules)
        .unwrap();
    *scene.world.resolved_terrain = terrain;
    let target = scene.world.substrate.entities.get(yard).unwrap();
    let center = crate::sim::movement::ground_pose::object_get_coords(
        target,
        scene.world.resolved_terrain.as_ref(),
    );
    let center = crate::sim::projectile::ProjectileCoord::new(center.x, center.y, center.z);
    let endpoint = super::fire_coord::effect_target_coordinate(
        &scene.world.substrate.entities,
        &scene.world.interner,
        &scene.world.terrain_objects,
        scene.world.resolved_terrain.as_ref(),
        &scene.world.shared_cell_dummy,
        &scene.rules,
        ProjectileTarget::Entity(yard),
    )
    .unwrap();
    assert_ne!(
        center, endpoint,
        "retail yard TargetCoordOffset exercises the different target virtuals"
    );
    let parent = scene.launch();
    scene.world.lifecycle_outputs.clear_for_test();
    scene.detonate(parent);
    let child = scene
        .world
        .projectiles
        .iter()
        .map(|(_, p)| p)
        .find(|p| p.target() == ProjectileTarget::Entity(yard))
        .expect("yard participates in the rings");
    assert_eq!(child.position(), center);
    assert_eq!(child.launch_target(), center);
    assert!(
        scene
            .world
            .lifecycle_outputs
            .iter()
            .any(|e| matches!(e,LifecycleOutput::LaserCreated(b) if b.to == endpoint))
    );
}

#[test]
fn elite_bounces_recurse_only_when_children_get_their_logic_visits() {
    let Some(mut scene) = PrismScene::new(false, true) else {
        return;
    };
    let parent = scene.launch();
    scene.world.lifecycle_outputs.clear_for_test();
    scene.detonate(parent);
    let first_child = scene
        .world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != parent)
        .map(|(&id, _)| id)
        .min()
        .unwrap();
    assert_eq!(scene.world.projectiles.len(), 6);
    assert!(
        scene
            .world
            .projectiles
            .iter()
            .filter(|(id, _)| **id != parent)
            .all(|(_, p)| scene
                .world
                .interner
                .resolve(p.payload().projectile_type().unwrap())
                == "SuperSmallCometP")
    );
    assert_eq!(
        scene
            .world
            .lifecycle_outputs
            .iter()
            .filter(|e| matches!(e, LifecycleOutput::LaserCreated(_)))
            .count(),
        5
    );
    for _ in 0..20 {
        let session = &mut *scene.world.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        scene.world.visit_combat_tail(
            first_child,
            &scene.rules,
            None,
            &mut FrameEffects::default(),
        );
        scene.world.flush_pending_delete();
    }
    assert_eq!(
        scene.world.projectiles.len(),
        1,
        "all child generations retire; parent is deliberately outside this tail boundary"
    );
    assert!(scene.world.projectiles.get(parent).is_some());
    assert!(
        scene
            .world
            .lifecycle_outputs
            .iter()
            .filter(|e| matches!(e, LifecycleOutput::LaserCreated(_)))
            .count()
            > 5,
        "visited elite children emit ordinary Comet fragments"
    );
}

#[test]
fn stock_truck_death_clears_already_born_child_owners_but_preserves_beams() {
    let Some(mut scene) = PrismScene::at(true, false, 14) else {
        return;
    };
    scene
        .world
        .substrate
        .entities
        .get_mut(scene.source)
        .unwrap()
        .health
        .set_for_test(1);
    let owner = scene
        .world
        .substrate
        .entities
        .get(scene.source)
        .unwrap()
        .owner();
    let parent = scene.launch();
    scene.world.lifecycle_outputs.clear_for_test();
    scene.detonate(parent);
    assert!(
        !scene
            .world
            .substrate
            .entities
            .get(scene.source)
            .unwrap()
            .lifecycle
            .object_alive()
    );
    let children: Vec<_> = scene
        .world
        .projectiles
        .iter()
        .filter(|(id, _)| **id != parent)
        .map(|(_, p)| p)
        .collect();
    assert_eq!(children.len(), 5);
    assert!(
        children
            .iter()
            .all(|p| p.source_id() == super::RAD_NO_ATTACKER)
    );
    let beams: Vec<_> = scene
        .world
        .lifecycle_outputs
        .iter()
        .filter_map(|e| {
            if let LifecycleOutput::LaserCreated(b) = e {
                Some(b)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(beams.len(), 5);
    assert!(
        beams
            .iter()
            .all(|b| b.color == super::laser::LaserColor::House(owner))
    );
}
