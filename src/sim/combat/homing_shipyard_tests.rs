use super::{CombatEmit, TargetKind, build_attacker_snapshot, combat_weapon, world_fire};
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};

struct Scene {
    world: Simulation,
    rules: RuleSet,
    source: u64,
    target: u64,
}

impl Scene {
    fn new(kind: &str) -> Option<Self> {
        let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
        let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
        intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        let source = world
            .spawn_object("FV", "Americans", 9, 16, 64, &rules)
            .unwrap();

        let terrain = world.resolved_terrain.take();
        let target = world
            .spawn_object(kind, "Russians", 16, 16, 0, &rules)
            .unwrap();
        *world.resolved_terrain = terrain;
        world
            .assign_target_represented(
                source,
                Some(TargetKind::Entity(target)),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        Some(Self {
            world,
            rules,
            source,
            target,
        })
    }

    fn centre(&self) -> ProjectileCoord {
        let point = crate::sim::movement::ground_pose::object_get_coords(
            self.world.substrate.entities.get(self.target).unwrap(),
            self.world.resolved_terrain.as_ref(),
        );
        ProjectileCoord::new(point.x, point.y, point.z)
    }

    fn launch(&mut self) -> u64 {
        self.world.session.set_binary_frame_for_test(100);
        let actor = self.world.substrate.entities.get(self.source).unwrap();
        let object = self.rules.object("FV").unwrap();
        let selected = combat_weapon::resolve_weapon_index(
            &self.rules,
            actor,
            object,
            0,
            &self.world.substrate.entities,
            &self.world.interner,
        )
        .unwrap();
        assert_eq!(selected.weapon.id, "HoverMissile");
        let target = self.world.substrate.entities.get(self.target).unwrap();
        let shot = world_fire::AdmittedFire {
            snap: build_attacker_snapshot(actor, TargetKind::Entity(self.target), None),
            obj: object,
            selected,
            target_coords: super::target_coords(target),
            target_type_ref: target.type_ref(),
            is_garrison: false,
        };
        let id = world_fire::emit_admitted_fire(
            &mut self.world,
            &self.rules,
            shot,
            100,
            &mut CombatEmit::default(),
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
        let bullet = self.world.projectiles.get(id).unwrap();
        assert_eq!(bullet.guidance().unwrap().rot, 60);
        assert_eq!(bullet.target(), ProjectileTarget::Entity(self.target));
        assert_eq!(bullet.launch_target(), self.centre());
        assert_eq!(bullet.proximity_reference(), self.centre());
        assert_eq!(bullet.last_target_position(), self.centre());
        id
    }

    fn visit(&mut self, id: u64) {
        let session = &mut *self.world.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        self.world
            .visit_combat_tail(id, &self.rules, None, &mut FrameEffects::default());
    }
}
