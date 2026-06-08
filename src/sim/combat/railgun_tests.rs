use crate::rules::ini_parser::IniFile;
use crate::rules::particle_system_type::ParticleSystemBehavesLike;
use crate::rules::retail_ini_fixture::RetailBattleRules;
use crate::sim::combat::{DeathEffects, TargetKind};
use crate::sim::command::Command;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::vision::FogState;
use crate::sim::world::FrameEffects;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::util::fixed_math::SimFixed;
use serde_json::Value;
use std::collections::BTreeMap;

fn railgun_rules() -> Option<RetailBattleRules> {
    crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[MTNK]\nPrimary=LtRail\n\
         [LtRail]\nDamage=0\nAmbientDamage=150\nROF=60\nRange=6\n\
         Projectile=InvisibleLow\nSpeed=100\nWarhead=RailShot2\nAnim=GUNFIRE\n\
         IsRailgun=true\nAttachedParticleSystem=SmallRailgunSys\nReport=BIGGGUN1\n",
    ))
}

#[test]
fn a_railgun_shot_strikes_the_line_and_holds_its_particle_system() {
    let Some(patched) = railgun_rules() else {
        return;
    };
    let rules = &patched.rules;
    let weapon = rules.weapon("LtRail").unwrap();
    assert!(weapon.is_railgun);
    assert_eq!(
        (
            weapon.ambient_damage,
            rules.combat_damage.railgun_damage_radius
        ),
        (150, 0x80)
    );

    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x7A11_6A00);
    *sim.fog = FogState::new(32, 32);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let source = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
        .unwrap();
    let target = sim
        .spawn_object("SMCV", "Russians", 20, 16, 192, rules)
        .unwrap();
    let on_line = sim
        .spawn_object("SMCV", "Russians", 18, 16, 192, rules)
        .unwrap();
    let off_line = sim
        .spawn_object("SMCV", "Russians", 18, 18, 192, rules)
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, 20, 16);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: source,
            target_id: target
        },
        Some(rules),
    ));
    let health = |sim: &crate::sim::world::Simulation, id| {
        sim.substrate.entities.get(id).unwrap().health.current()
    };
    let grid = path_grid_snapshot(&sim.path_grid).unwrap();
    let fired = (0..64).find(|_| {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        sim.fire_events
            .iter()
            .any(|shot| shot.attacker_id == source)
    });
    assert!(
        fired.is_some(),
        "the railgun Grizzly did not fire within 64 ticks"
    );

    assert_eq!(health(&sim, target), 850);
    assert_eq!(health(&sim, on_line), 850);
    assert_eq!(health(&sim, off_line), 1000);
    let system = sim
        .substrate
        .entities
        .get(source)
        .unwrap()
        .seldom
        .railgun_particle_system
        .system()
        .expect("FireAt links the Railgun system");
    let held = sim.particle_systems().get(system).unwrap();
    assert_eq!(
        rules.particle_system_type(held.type_id()).behaves_like,
        ParticleSystemBehavesLike::Railgun
    );
    let aim = super::world_fire::object_get_coords(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        target,
    )
    .unwrap();
    assert_eq!(held.target_coords().to_array(), [aim.x, aim.y, aim.z]);

    for _ in 0..70 {
        sim.fire_events.clear_for_test();
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        assert!(
            !sim.fire_events
                .iter()
                .any(|shot| shot.attacker_id == source),
            "a second shot while +0x314 is live"
        );
    }
    let cleared = (0..20).any(|_| {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        sim.substrate
            .entities
            .get(source)
            .unwrap()
            .seldom
            .railgun_particle_system
            .system()
            .is_none()
    });
    assert!(cleared, "the expired Railgun system clears +0x314");
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_detached_railgun_never_holds_its_particle_system() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(patched) =
        crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
            "[MTNK]\nPrimary=LtRail\n\
             [LtRail]\nDamage=0\nAmbientDamage=150\nROF=20\nRange=6\n\
             Projectile=InvisibleLow\nSpeed=100\nWarhead=RailShot2\n\
             IsRailgun=true\nIsDetachedRailgun=yes\nAttachedParticleSystem=SmallRailgunSys\n",
        ))
    else {
        return;
    };
    let rules = &patched.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x7A11_6A01);
    *sim.fog = FogState::new(32, 32);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let source = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
        .unwrap();
    let target = sim
        .spawn_object("SMCV", "Russians", 20, 16, 192, rules)
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, 20, 16);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: source,
            target_id: target
        },
        Some(rules),
    ));
    let grid = path_grid_snapshot(&sim.path_grid).unwrap();
    let mut shots = 0;
    for _ in 0..64 {
        sim.fire_events.clear_for_test();
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if sim
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == source)
        {
            shots += 1;
            let firer = sim.substrate.entities.get(source).unwrap();
            assert!(firer.seldom.railgun_particle_system.system().is_none());
            assert!(!sim.particle_systems().is_empty());
        }
    }
    assert!(
        shots >= 2,
        "only {shots} detached railgun shots in 64 ticks"
    );
}
