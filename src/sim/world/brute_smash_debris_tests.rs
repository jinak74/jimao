use super::{FrameEffects, TickLane};
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::WeaponSlot;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::command_schedule::queue_command;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_rule_animation_lists;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_object_admission::admit_projectile;
use crate::sim::world::sim_object_admission::debug_assert_logic_membership_consistent;

fn bound_retail_rules(
    patch: Option<&crate::rules::ini_parser::IniFile>,
) -> Option<crate::rules::ruleset::RuleSet> {
    let retail = if let Some(patch) = patch {
        crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(patch)?
    } else {
        crate::rules::retail_ini_fixture::retail_battle_rules()?
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("the Battle fixture already opened the retail install");
    let mut rules = retail.rules;
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    Some(rules)
}

enum SmashDebrisExpectation {
    StockMetallic,
    AuthoredTire,
}

fn brute_smash_emits_debris(elite: bool, expected: SmashDebrisExpectation) {
    let typed_tire = matches!(expected, SmashDebrisExpectation::AuthoredTire);

    let patch = typed_tire.then(|| {
        crate::rules::ini_parser::IniFile::from_str(
            "[Smashing]\nDebrisTypes=TIRE\nDebrisMaximums=4\n",
        )
    });
    let Some(rules) = bound_retail_rules(patch.as_ref()) else {
        return;
    };
    assert_eq!(rules.general.metallic_debris.len(), 15);
    assert_eq!(rules.general.metallic_debris.last().unwrap(), "D");
    for name in &rules.general.metallic_debris {
        let config = rules.art().anim_runtime_config(name).unwrap();
        if name != "D" {
            assert!(config.bouncer, "retail {name} is a bouncing chunk");
            assert!(
                config.raw_shp_frame_count.is_some_and(|frames| frames > 0),
                "{name} must bind its physical retail SHP, not a supplied frame count"
            );
        }
    }
    let weapon_name = if elite { "SmashE" } else { "Smash" };
    let weapon = rules.weapon(weapon_name).unwrap();
    assert_eq!(weapon.projectile.as_deref(), Some("InvisibleLow"));
    assert_eq!(weapon.warhead.as_deref(), Some("Smashing"));
    let warhead = rules.warhead("Smashing").unwrap();
    assert_eq!((warhead.min_debris, warhead.max_debris), (1, 3));
    let tire_id = if typed_tire {
        assert_eq!(warhead.debris_types, vec!["TIRE".to_string()]);
        assert_eq!(warhead.debris_maximums, vec![4]);
        let id = rules.voxel_anim_type_id_by_name("TIRE").unwrap();
        let tire = rules.voxel_anim_type(id);
        assert_eq!(tire.name, "TIRE");
        assert_eq!(tire.image, "TIRE");
        assert_eq!(tire.duration, 150);
        assert!(!tire.is_meteor && !tire.is_tiberium);
        assert!(tire.attached_system.is_none() && tire.start_sound.is_none());
        let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        let model = crate::assets::vxl_file::VxlFile::from_bytes(
            assets
                .get_ref("TIRE.VXL")
                .expect("physical retail TIRE model"),
        )
        .unwrap();
        assert!(!model.limbs.is_empty());
        assert!(model.limbs.iter().any(|limb| !limb.voxels.is_empty()));
        Some(id)
    } else {
        assert!(warhead.debris_types.is_empty());
        None
    };
    assert_eq!(rules.object("MTNK").unwrap().armor, "heavy");

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);

    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    resolve_rule_animation_lists(
        &mut sim.interner,
        &mut sim.bridge_explosions,
        &mut sim.metallic_debris,
        &rules,
    );
    let brute = sim
        .spawn_object("BRUTE", "Americans", 10, 10, 0, &rules)
        .expect("stock Brute Unlimbo on Clear ground");
    let tank = sim
        .spawn_object("MTNK", "Russians", 11, 10, 0, &rules)
        .expect("stock heavy tank Unlimbo on Clear ground");
    if elite {

        sim.substrate
            .entities
            .get_mut(brute)
            .unwrap()
            .veterancy
            .set_elite();
    }
    let source = sim.substrate.entities.get(brute).unwrap();
    let owner = source.owner();
    assert!(sim.houses.get(&owner).unwrap().is_human());
    assert_eq!(source.attack_target.target(), None);
    let target = sim.substrate.entities.get(tank).unwrap();
    let target_owner = target.owner();

    assert!(sim.houses.get(&target_owner).unwrap().current_iq() >= rules.general.iq_guard_area);
    assert_eq!(
        target.mission.current(),
        MissionId::from_known(MissionType::AreaGuard)
    );
    let initial_tank_health = target.health.current();
    assert_eq!(initial_tank_health, 300);

    sim.fog.mark_visible_for_owner(owner, 11, 10);
    sim.fog.mark_visible_for_owner(target_owner, 10, 10);
    sim.session.set_current_house_for_test(Some(owner));
    queue_command(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        CommandEnvelope::new(
            owner,
            1,
            Command::Attack {
                attacker_id: brute,
                target_id: tank,
            },
        ),
    );
    assert!(
        sim.anims().next().is_none(),
        "no editor-created or death debris"
    );
    assert!(sim.voxel_anims().iter().next().is_none());
    let mut saw_smash = false;
    for _ in 0..180 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        let output = sim
            .advance_app_frame(
                &commands,
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary Brute combat frame");
        assert!(output.tick.frame_committed);
        for shot in output
            .fire_events
            .iter()
            .filter(|shot| shot.attacker_id == brute)
        {
            assert_eq!(sim.interner.resolve(shot.weapon_id), weapon_name);
            assert_eq!(shot.weapon_slot, WeaponSlot::Secondary);
            assert_eq!(shot.target, TargetKind::Entity(tank));
            saw_smash = true;
        }
        let source = sim
            .substrate
            .entities
            .get(brute)
            .expect("Brute survives its first smash");
        assert!(source.lifecycle.object_alive() && source.health.current() > 0);
        let target = sim
            .substrate
            .entities
            .get(tank)
            .expect("first smash must not kill the tank");
        assert!(target.lifecycle.object_alive() && target.health.current() > 0);
        if target.health.current() < initial_tank_health {
            assert!(
                saw_smash,
                "a real admitted {weapon_name} FireAt precedes tank damage"
            );
            let debris: Vec<_> =
                sim.anims()
                    .filter(|(_, anim)| {
                        rules.general.metallic_debris.iter().any(|name| {
                            name.eq_ignore_ascii_case(sim.interner.resolve(anim.type_id()))
                        })
                    })
                    .collect();
            if let Some(tire_id) = tire_id {
                assert_eq!(initial_tank_health, 300);
                assert_eq!(
                    target.health.current(),
                    200,
                    "ordinary nonlethal Smash damage"
                );
                assert!(
                    debris.is_empty(),
                    "typed list suppresses MetallicDebris fallback"
                );
                let pieces: Vec<_> = sim.voxel_anims().iter().collect();
                assert!(
                    !pieces.is_empty(),
                    "authored Smashing DebrisTypes=TIRE hit must construct VoxelAnim debris before the frame ends"
                );
                let target_coord = crate::sim::movement::ground_pose::object_get_coords(
                    target,
                    sim.resolved_terrain.as_ref(),
                );
                for (_, piece) in pieces {
                    assert_eq!(piece.type_id(), tire_id);
                    assert_eq!(
                        piece.owner_house(),
                        None,
                        "Bullet passes a null debris owner"
                    );
                    assert!(piece.in_logic_vector() && !piece.marked_for_deletion());
                    assert!(
                        piece.duration() > 0
                            && piece.duration() <= rules.voxel_anim_type(tire_id).duration
                    );

                    let coord = piece.world_coord();
                    assert_eq!(coord.x.div_euclid(256), target_coord.x.div_euclid(256));
                    assert_eq!(coord.y.div_euclid(256), target_coord.y.div_euclid(256));
                    assert!(piece.bounce().position_leptons().z > target_coord.z);
                }
            } else {
                assert!(
                    !debris.is_empty(),
                    "nonlethal stock {weapon_name} hit must construct Smashing MetallicDebris before the frame ends; tank health {} -> {}, Brute health {}",
                    initial_tank_health,
                    target.health.current(),
                    source.health.current(),
                );
            }
            let ids: Vec<_> = if typed_tire {
                sim.voxel_anims().iter().map(|(&id, _)| id).collect()
            } else {
                debris.iter().map(|(id, _)| **id).collect()
            };
            let mut expected_children = std::collections::BTreeSet::new();
            for (_, anim) in &debris {
                assert_eq!(anim.draw_flags(), 0x600);
                assert_eq!(anim.owner_entity(), None);
                assert_eq!(anim.owner_house(), None);
                assert_eq!(anim.attached_bullet(), None);
                assert!(
                    anim.in_logic_vector(),
                    "constructor admits each piece to live Logic"
                );
                let config = rules
                    .art()
                    .anim_runtime_config(sim.interner.resolve(anim.type_id()))
                    .unwrap();
                expected_children.extend(config.trailer_anim.iter().cloned());
                expected_children.extend(config.expire_anim.iter().cloned());
            }

            sim.queue_command(CommandEnvelope::new(
                owner,
                sim.session.tick() + 1,
                Command::Move {
                    entity_id: brute,
                    target_rx: 3,
                    target_ry: 3,
                },
            ));

            let mut restored = if elite {
                None
            } else {
                let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "brute-debris", 0);
                let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
                    .unwrap()
                    .sim;

                assert_eq!(
                    loaded.scenario_rng.logical_state(),
                    crate::sim::rng::SimRng::new(0).logical_state()
                );
                *loaded.scenario_rng = (*sim.scenario_rng).clone();
                let main = (*sim.main_rng).clone();
                *loaded.main_rng = main.clone();
                *sim.main_rng = main;
                *loaded.mapgen_rng = (*sim.mapgen_rng).clone();
                loaded.restore_after_snapshot_load().unwrap();
                rebuild_caches_after_load(
                    &mut loaded.interner,
                    &loaded.terrain_objects,
                    &mut loaded.resolved_terrain,
                    &loaded.shared_cell_dummy,
                    &mut loaded.bridge_explosions,
                    &mut loaded.metallic_debris,
                    &mut loaded.terrain_speed_config,
                    (*sim.resolved_terrain).clone().unwrap(),
                    (*sim.terrain_speed_config).clone(),
                    &rules,
                );
                resolve_type_handles(&mut loaded.interner, &mut loaded.rule_handles, &rules);
                assert!(rebuild_dynamic_navigation(
                    loaded.playfield_bounds(),
                    &loaded.substrate.entities,
                    &loaded.interner,
                    &mut loaded.zone_grid,
                    &mut loaded.path_grid,
                    &mut loaded.structure_navigation_cells,
                    loaded.resolved_terrain.as_ref(),
                    loaded.bridge_state.as_ref(),
                    loaded.overlay_grid.as_ref(),
                    &rules
                ));
                assert_eq!(
                    loaded.state_hash(),
                    sim.state_hash(),
                    "live debris snapshot state; source owners {:?}; restored owners {:?}",
                    sim.hash_owner_diagnostics_for_test(),
                    loaded.hash_owner_diagnostics_for_test(),
                );
                Some(loaded)
            };
            let mut seen_children = std::collections::BTreeSet::new();
            let mut child_ids = std::collections::BTreeSet::new();
            for _ in 0..240 {
                let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
                sim.advance_app_frame(
                    &commands,
                    &rules,
                    33,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .expect("live debris continuation frame");
                if let Some(loaded) = &mut restored {
                    let commands = take_due_commands(&loaded.session, &mut loaded.pending_commands);
                    loaded
                        .advance_app_frame(
                            &commands,
                            &rules,
                            33,
                            TickLane::Ordinary,
                            &mut FrameEffects::default(),
                        )
                        .expect("restored live debris continuation frame");
                    assert_eq!(
                        loaded.state_hash(),
                        sim.state_hash(),
                        "debris continuation after internal snapshot"
                    );
                }
                for id in [brute, tank] {
                    let actor = sim
                        .substrate
                        .entities
                        .get(id)
                        .expect("both actors survive debris cleanup");
                    assert!(actor.lifecycle.object_alive() && actor.health.current() > 0);
                }
                for (id, anim) in sim.anims() {
                    let name = sim.interner.resolve(anim.type_id());
                    if expected_children.contains(name) {
                        seen_children.insert(name.to_owned());
                        child_ids.insert(*id);
                    }
                }
                if ids
                    .iter()
                    .all(|&id| sim.anim(id).is_none() && sim.voxel_anims().get(id).is_none())
                    && child_ids.iter().all(|&id| sim.anim(id).is_none())
                {
                    assert_eq!(
                        seen_children, expected_children,
                        "produced pieces run their retail smoke/landing children"
                    );
                    assert!(
                        ids.iter()
                            .chain(&child_ids)
                            .all(|id| !sim.substrate.pending_delete.contains_object(id))
                    );
                    assert!(
                        ids.iter()
                            .all(|&id| sim.display_layers().layer_of(id).is_none())
                    );
                    debug_assert_logic_membership_consistent(
                        &sim.substrate.logic,
                        &sim.substrate.entities,
                        &sim.substrate.anims,
                        &sim.substrate.voxel_anims,
                        &sim.substrate.spotlights,
                        &sim.substrate.particle_systems,
                        &sim.terrain_objects,
                        &sim.projectiles,
                        &sim.waves,
                        sim.smudge_grid.as_ref(),
                    );
                    return;
                }
            }
            panic!(
                "produced chunks and their observed smoke/landing children must retire through ordinary live Logic and pending-delete cleanup"
            );
        }
    }
    panic!("ordinary stock {weapon_name} Attack must produce a nonlethal tank hit");
}

#[test]
#[ignore = "slow; CI runs it"]
fn brute_nonlethal_smash_emits_stock_and_authored_typed_warhead_debris() {
    for (elite, expectation) in [
        (false, SmashDebrisExpectation::StockMetallic),
        (true, SmashDebrisExpectation::StockMetallic),
        (false, SmashDebrisExpectation::AuthoredTire),
    ] {
        brute_smash_emits_debris(elite, expectation);
    }
}

fn native_bounce_fields(body: &crate::sim::bounce::BounceState) -> serde_json::Value {
    serde_json::json!({
        "elasticity_bits": body.elasticity().bits(),
        "gravity_bits": body.gravity().bits(),
        "clamp_bits": body.angular_velocity_magnitude().bits(),
        "position_bits": body.position().map(|v| v.bits()),
        "velocity_bits": body.velocity().map(|v| v.bits()),
        "orientation_bits": body.orientation().map(|v| v.bits()),
        "rotation_bits": body.rotation().map(|v| v.bits()),
    })
}
