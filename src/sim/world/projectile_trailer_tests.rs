use super::{Simulation, techno_ai::ObjectAiCtx};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::anim_class::AnimObject;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
    ProjectileTarget, ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState,
    TargetExpiryPolicy,
};
use crate::sim::rng::SimRng;
use crate::sim::world::sim_object_admission::admit_projectile;
use crate::util::save_codec;
use serde_json::{Value, json};

fn case<'a>(corpus: &'a Value, name: &str) -> &'a Value {
    corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap()
}

fn coord(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
        value[2].as_i64().unwrap() as i32,
    )
}

fn rng_state(state: crate::sim::rng::SimRngLogicalState) -> Value {
    let hex = state.native_state_hex();
    let raw: Vec<u8> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    json!({"cursor": [state.index_a, state.index_b],
        "sha256": crate::util::sha256::sha256_hex(&raw)})
}

fn rngs(sim: &Simulation) -> Value {
    json!({"main": rng_state(sim.main_rng.logical_state()), "scenario": rng_state(sim.scenario_rng.logical_state())})
}

fn anim_state(sim: &Simulation, anim: &AnimObject) -> Value {
    let p = anim.world_coord();
    json!({
        "native_id": anim.native_unique_id(),
        "alive": !sim.substrate.pending_delete.contains_object(&anim.stable_id()),
        "position": [p.x,p.y,p.z],
        "stage": anim.runtime().current_frame,
        "timer": [anim.runtime().frame_timer.start_frame(), anim.runtime().frame_timer.duration()],
        "rate": anim.runtime().rate_reload,
        "step": anim.runtime().frame_step,
        "owner_object": anim.owner_entity().unwrap_or(0),
        "bullet": anim.attached_bullet().unwrap_or(0),
        "z_adjust": anim.z_adjust(),
        "delay": anim.runtime().delay_remaining,
        "draw_flags": anim.draw_flags(),
        "loops": anim.runtime().loop_remaining,
        "brand_new": anim.runtime().first_ai_guard,
    })
}

fn counts(sim: &Simulation) -> Value {
    json!({"bullets":sim.projectiles.len(), "anims":sim.substrate.anims.len(),
        "pending":sim.substrate.pending_delete.len()})
}

fn scene(row: &Value, terminal: bool, rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = Simulation::with_seed(31);
    *sim.main_rng = SimRng::new(31);
    *sim.scenario_rng = SimRng::new(31);
    sim.session
        .set_binary_frame_for_test(row["supplied"]["frame"].as_i64().unwrap() as u32);
    *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(
        row["before_native_id"].as_u64().unwrap() as u32,
    ));
    assert_eq!(
        rngs(&sim),
        row["before_rng"],
        "original seeded entry boundary"
    );
    let position = coord(&row["supplied"]["position"]);
    let target = if terminal {
        ProjectileTarget::Entity(999)
    } else {
        ProjectileTarget::Cell { rx: 16, ry: 20 }
    };
    let payload = ProjectilePayload::new(
        0,
        sim.interner.intern("AP"),
        rules
            .weapon("SubTorpedo")
            .unwrap()
            .projectile
            .as_deref()
            .map(|name| sim.interner.intern(name)),
        rules.weapon("SubTorpedo").unwrap().bright,
    )
    .with_installed_weapon(Some(sim.interner.intern("SubTorpedo")));

    let spawn = ProjectileSpawn {
        native_unique_id: row["bullet_native_id"].as_i64().unwrap() as i32,
        line_trail: None,
        flat: false,
        source_id: 0,
        origin: position,
        target,
        initial_target_position: ProjectileCoord::new(4224, 5248, 624),
        payload,
        speed_leptons_per_frame: 64,
        velocity: ProjectileVelocity::new(64, 0, 0),
        trajectory: ProjectileTrajectory::Straight,
        guidance: None,
        visual: ProjectileVisualState::new(0, 0, 0),
        arm_frames: 0,
        fuse_frames: None,
        ranged_fuse: false,
        tracks_target: false,
        target_expiry: TargetExpiryPolicy::Expire,
        collision: ProjectileCollisionPolicy::NONE,
    };
    let id = sim.substrate.allocate_stable_id();
    admit_projectile(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        id,
        spawn,
    );
    (sim, id)
}

fn only_bubble(sim: &Simulation) -> u64 {
    let ids: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .filter_map(|(id, anim)| {
            (sim.interner.resolve(anim.type_id()) == "BBBLELRG").then_some(*id)
        })
        .collect();
    assert_eq!(ids.len(), 1);
    ids[0]
}

fn scalable_unit_scene(shots: usize) -> Option<(Simulation, RuleSet, u64, u64)> {

    let fixture = crate::test_fixture::once_per_process("scalable Cannon Battle rules", || {
        crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
            "[Cannon]\nImage=SUBT\nScalable=yes\n",
        ))
    })?
    .with_fresh_serial();
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let mut rules = fixture.rules;
    assert_eq!(rules.object("MTNK").unwrap().primary(), Some("105mm"));
    assert_eq!(
        rules.weapon("105mm").unwrap().projectile.as_deref(),
        Some("Cannon")
    );
    let kind = rules.projectile("Cannon").unwrap();
    assert!(kind.scalable);
    assert_eq!(kind.trailer.as_deref(), Some("BBBLELRG"));
    assert_eq!(kind.spawn_delay, 3);
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    let tank = sim
        .spawn_object("MTNK", "Americans", 10, 20, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 13, 20, 0, &rules)
        .unwrap();

    sim.assign_target_represented(
        tank,
        Some(crate::sim::combat::TargetKind::Entity(target)),
        &rules,
        &mut super::FrameEffects::default(),
    )
    .unwrap();
    for _ in 0..shots {
        let before = sim.projectiles.len();
        sim.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::Direct {
                id: tank,
                target: crate::sim::combat::TargetKind::Entity(target),
                weapon_index: 0,
            },
            &rules,
            None,
            &mut super::FrameEffects::default(),
        );
        assert_eq!(
            sim.projectiles.len(),
            before + 1,
            "each actual FireAt returned a Bullet"
        );
    }
    assert!(
        sim.substrate
            .anims
            .iter()
            .all(|(_, anim)| { sim.interner.resolve(anim.type_id()) != "BBBLELRG" })
    );
    Some((sim, rules, tank, target))
}

#[test]
fn scalable_unit_shots_emit_a_real_trailer_on_the_shared_eighth_member_cadence() {
    let Some((mut sim, rules, _, _)) = scalable_unit_scene(8) else {
        return;
    };
    let ids: Vec<_> = sim.projectiles.iter().map(|(&id, _)| id).collect();
    assert_eq!(sim.projectiles.scalable_members(), ids);
    let kind = sim.interner.get("Cannon").unwrap();
    assert_eq!(sim.projectiles.scaled_spawn_delay(kind), 4);
    let (&bullet, projectile) = sim.projectiles.iter().next().unwrap();
    let origin = projectile.position();
    sim.session.set_binary_frame_for_test(4);
    sim.object_ai_visit_one_with_effects(bullet, &rules, &mut ObjectAiCtx::default());
    let bubble = only_bubble(&sim);
    let position = sim.anim(bubble).unwrap().world_coord();
    assert_eq!(
        [position.x, position.y, position.z],
        [origin.x, origin.y, origin.z],
        "the real Anim constructor receives pre-flight Location"
    );
    assert!(sim.substrate.logic.as_slice().contains(&bubble));
    assert_ne!(sim.projectiles.get(bullet).unwrap().position(), origin);
}

fn restored(sim: &Simulation) -> Simulation {
    let bytes = crate::sim::snapshot::GameSnapshot::save(sim, 0, 0, "trailer", 0);
    let mut result = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;

    *result.main_rng = (*sim.main_rng).clone();
    *result.mapgen_rng = (*sim.mapgen_rng).clone();
    result.restore_after_snapshot_load().unwrap();
    result
}

#[test]
fn scalable_unit_target_and_direct_share_enrollment_but_failed_launch_does_not() {
    let Some((mut sim, rules, tank, target)) = scalable_unit_scene(0) else {
        return;
    };
    let source = sim.substrate.entities.get_mut(tank).unwrap();
    source.body_facing.snap(0x4000, 0);
    source.barrel_facing.as_mut().unwrap().snap(0x4000, 0);
    sim.commit_fire_visit(
        crate::sim::combat::world_fire::FireVisit::UnitTarget(tank),
        &rules,
        None,
        &mut super::FrameEffects::default(),
    );
    let ids: Vec<_> = sim.projectiles.iter().map(|(&id, _)| id).collect();
    assert_eq!(
        ids.len(),
        1,
        "the actual UnitTarget admission fires one shot"
    );
    assert_eq!(sim.projectiles.scalable_members(), ids);

    sim.assign_target_represented(tank, None, &rules, &mut super::FrameEffects::default())
        .unwrap();
    sim.commit_fire_visit(
        crate::sim::combat::world_fire::FireVisit::Direct {
            id: tank,
            target: crate::sim::combat::TargetKind::Entity(target),
            weapon_index: 0,
        },
        &rules,
        None,
        &mut super::FrameEffects::default(),
    );
    assert_eq!(sim.projectiles.len(), 1);
    assert_eq!(
        sim.projectiles.scalable_members(),
        ids,
        "a null returned Bullet cannot enroll"
    );
}
