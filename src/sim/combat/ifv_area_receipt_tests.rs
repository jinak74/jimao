use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

#[test]
#[ignore = "slow; run when changing what it covers"]
fn area_ic_primary_cell_controls_cross_cell_health() {
    let Some((base, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let processed = RulesLayerStack::new(base)
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    assert_eq!(rules.object("MTNK").unwrap().primary(), Some("105mm"));
    let damage = rules.weapon("105mm").unwrap().damage;
    assert_eq!(damage, 65);

    for protected_primary in [false, true] {
        let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
        world.session.set_binary_frame_for_test(100);
        for cell in world
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cells_mut_for_test()
        {
            cell.level = 6;
        }
        let mut ids = Vec::new();
        for (primary, x) in [(true, 2788), (false, 2828)] {
            let id = world
                .spawn_object("MTNK", "Americans", (x / 256) as u16, 20, 0, &rules)
                .unwrap();
            let target = world.substrate.entities.get_mut(id).unwrap();
            target
                .position
                .set_sub_x_for_test(SimFixed::from_num(x % 256));
            target.position.set_sub_y_for_test(SimFixed::from_num(128));
            target.position.set_exact_z_leptons_for_test(Some(624));
            target.health.set_for_test(100);
            if primary == protected_primary {
                target.invulnerability = Some(InvulnerabilityState::new(
                    crate::sim::timer::CdTimer::started(100, 10),
                    InvulnKind::IronCurtain,
                ));
            }
            ids.push((id, primary));
        }
        intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        let wh = world.interner.intern("AP");
        let weapon = world.interner.intern("105mm");
        let payload = super::combat_tests::payload_from_weapon(
            damage,
            wh,
            weapon,
            &rules,
            &mut world.interner,
        );
        let target = ProjectileTarget::Cell { rx: 10, ry: 20 };
        let bullet = world.construct_projectile(RAD_NO_ATTACKER, target, payload, &rules);
        let impact = ProjectileCoord::new(2808, 5248, 624);
        world
            .projectiles
            .get_mut(bullet)
            .unwrap()
            .set_position_for_test(impact);
        commit_projectiles(
            &mut world,
            &mut ReceiverRun::default(),
            &[ProjectileDetonation {
                projectile_id: bullet,
                source_id: RAD_NO_ATTACKER,
                target,
                impact,
                payload,
                reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
            }],
            &rules,
            None,
        );
        for (id, primary) in ids {
            let health = world.substrate.entities.get(id).unwrap().health.current();

            assert_eq!(health < 100, primary && !protected_primary);
            assert!(health > 0);
        }
    }
}
