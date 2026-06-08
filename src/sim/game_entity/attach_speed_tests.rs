use super::*;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::game_entity::attach_effect::receiver::apply_ares_attach_effect_detonation;
use crate::sim::game_entity::attach_effect::receiver::limbo_ares_attach_effects;
use crate::sim::game_entity::attach_effect::receiver::update_ares_attach_effects;
use crate::sim::game_entity::attach_effect::receiver::validate_attached_stats_after_restore;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::current_speed_for_test;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::{
    combat::{TargetKind, world_fire::FireVisit},
    components::DriveCoord,
    projectile::ProjectileCoord,
    world::{FrameEffects, ObjectAiCtx, Simulation},
};
use crate::util::{fixed_math::SIM_ONE, native_x87::NativeF64Bits};

fn scene() -> (Simulation, RuleSet, u64, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=EMITTER\n1=MOVER\n[Warheads]\n0=SLOW\n1=NEUTRAL\n\
         [EMITTER]\nStrength=400\nArmor=heavy\nSpeed=6\nPrimary=PULSE\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [MOVER]\nStrength=1000\nArmor=heavy\nSpeed=4\nROT=255\nAccelerates=no\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [PULSE]\nDamage=0\nROF=50\nRange=9.5\nSpeed=100\nProjectile=INVIS\nWarhead=SLOW\n\
         [INVIS]\nAirburst=yes\nInviso=yes\nAG=yes\nAA=no\n\
         [SLOW]\nCellSpread=.7\nVerses=3%,3%,3%,3%,3%,3%,3%,3%,3%,3%,3%\n\
         AffectsAllies=yes\nAttachEffect.Duration=60\nAttachEffect.SpeedMultiplier=0.2\nAttachEffect.DiscardOnEntry=yes\n\
         [NEUTRAL]\nCellSpread=.7\nVerses=3%,3%,3%,3%,3%,3%,3%,3%,3%,3%,3%\n\
         AffectsAllies=yes\nAttachEffect.Duration=5\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    let target = sim
        .spawn_object("MOVER", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let source = sim
        .spawn_object("EMITTER", "Americans", 12, 10, 0, &rules)
        .unwrap();
    sim.resolve_type_handles(&rules);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .foot_speed
        .set_speed_fraction(SIM_ONE);
    (sim, rules, target, source)
}

fn hit(sim: &mut Simulation, rules: &RuleSet, target: u64, source: u64, wh: &str) {
    let coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    let house = sim.entities().get(source).unwrap().owner();
    apply_ares_attach_effect_detonation(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        ProjectileCoord::new(coord.x, coord.y, coord.z),
        Some(house),
        rules.warhead(wh).unwrap(),
        rules,
    );
}

fn bits(value: &serde_json::Value) -> NativeF64Bits {
    let text = value.as_str().unwrap();
    let bytes = std::array::from_fn(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap());
    NativeF64Bits::from_bits(u64::from_le_bytes(bytes))
}

#[test]
fn attached_speed_parent_bullet_reaches_drive_and_validated_snapshot() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, target, source) = scene();
    sim.commit_fire_visit(
        FireVisit::Direct {
            id: source,
            target: TargetKind::Entity(target),
            weapon_index: 0,
        },
        &rules,
        None,
        &mut FrameEffects::empty(),
    );
    let bullets: Vec<_> = sim.projectiles.iter().map(|(&id, _)| id).collect();
    assert_eq!(bullets.len(), 1);
    for id in bullets {
        sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default());
    }
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .entries[0]
            .remaining,
        60
    );
    assert_eq!(
        current_speed_for_test(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            target,
            &rules
        ),
        1
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "attached speed", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    validate_attached_stats_after_restore(
        &loaded.substrate.entities,
        &loaded.substrate.pending_delete,
        &loaded.interner,
        &rules,
    )
    .unwrap();
    assert_eq!(
        loaded.entities().get(target).unwrap().foot_speed,
        sim.entities().get(target).unwrap().foot_speed
    );
    loaded
        .substrate
        .entities
        .get_mut(target)
        .unwrap()
        .set_attached_speed(NativeF64Bits::ONE);
    assert!(
        validate_attached_stats_after_restore(
            &loaded.substrate.entities,
            &loaded.substrate.pending_delete,
            &loaded.interner,
            &rules
        )
        .is_err(),
        "stale derived speed is rejected, not silently repaired"
    );

    let (mut ordinary, _, normal_target, normal_source) = scene();
    sim.techno_limbo_with_rules(source, &rules);
    ordinary.techno_limbo_with_rules(normal_source, &rules);
    let start = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).unwrap().position,
    );
    for (world, id, attached) in [
        (&mut sim, target, true),
        (&mut ordinary, normal_target, false),
    ] {
        assert!(world.apply_command(
            "Russians",
            &crate::sim::command::Command::Move {
                entity_id: id,
                target_rx: 10,
                target_ry: 20,
            },
            Some(&rules)
        ));
        let first_tick = world.session.tick();
        for visit in 1..=16_u64 {
            let result = world.advance_tick(&[], Some(&rules), None, None, 67);
            assert!(
                result.frame_committed,
                "movement frame {visit} was admitted"
            );
            assert_eq!(result.tick, first_tick + visit);
            if attached {
                assert_eq!(
                    world
                        .entities()
                        .get(id)
                        .unwrap()
                        .seldom
                        .ares
                        .attach_effects
                        .entries[0]
                        .remaining,
                    60 - visit as i32,
                    "one attachment update per admitted Drive visit"
                );
            }
        }
    }
    let distance = |world: &Simulation, id| {
        let p = crate::sim::movement::ground_pose::position_world_coord(
            &world.entities().get(id).unwrap().position,
        );
        (p.x - start.x).abs() + (p.y - start.y).abs()
    };
    let slowed = distance(&sim, target);
    assert!(slowed > 0, "the slowed Drive still advances");
    assert!(
        distance(&ordinary, normal_target) > slowed,
        "Drive uses the attachment, not only the read-only getter"
    );
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .entries[0]
            .remaining,
        44
    );
}
