use super::*;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::ShipLocomotionRuntime;
use crate::sim::rng::SimRng;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::sim::world::sim_state_access::rng_state;
use crate::util::fixed_math::SimFixed;

fn fixture(relative_z: i32) -> (Simulation, RuleSet, u64) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nWake=WAKE1\n[VehicleTypes]\n0=TEST\n\
         [TEST]\nStrength=800\nNaval=yes\nWeight=4\nCrewed=no\n\
         Speed=4\nSpeedType=Float\nMovementZone=Water\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n",
    ))
    .unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[WAKE1]\nEnd=10\nRate=100\n"),
    ));
    rules.bind_anim_frame_count_for_test("WAKE1", 10);
    let mut sim = Simulation::new();
    super::super::lifecycle_tests::install_common_raw_terrain(&mut sim, 128, 82, 2, None);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    let id = sim.substrate.allocate_stable_id();
    let mut entity = GameEntity::test_default(id, "TEST", "Americans", 113, 59);
    entity.set_type_ref_for_test(sim.interner.intern("TEST"));
    entity.set_owner_for_test(owner);
    entity.set_category_for_test(EntityCategory::Unit);
    entity.health.set_for_test(0);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(false);
    entity.position.set_sub_x_for_test(SimFixed::from_num(128));
    entity.position.set_sub_y_for_test(SimFixed::from_num(128));
    entity.position.set_z_for_test(2);
    entity
        .position
        .set_exact_z_leptons_for_test(Some(208 + relative_z));
    sim.substrate.entities.insert(entity);

    sim.substrate.begin_receiver_kill_record(id);
    sim.record_the_kill(
        id,
        crate::sim::combat::KillSource::Techno(None),
        crate::sim::combat::KillCallback::Terminal,
        crate::sim::world::UninitContext::new(&rules),
    );
    Simulation::close_kill_record(&mut sim.substrate, id);
    begin_ship_sinking(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        id,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    (sim, rules, id)
}

#[test]
fn sinking_state_is_hashed_and_survives_snapshot() {
    use crate::sim::snapshot::GameSnapshot;

    let (mut sim, rules, id) = fixture(-125);
    sim.session.set_map_name_for_test("SINK.MAP".to_owned());

    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);

    *sim.scenario_rng = SimRng::new(0);
    let active_hash = sim.state_hash();
    Simulation::sinking_edge_sounds(
        &sim.interner,
        &mut sim.substrate,
        &mut sim.sound_events,
        id,
        &rules,
    );
    assert_ne!(
        sim.state_hash(),
        active_hash,
        "the observed sound edge is authority"
    );
    let expected_hash = sim.state_hash();
    let bytes = GameSnapshot::save_validated(&sim, 17, 18, "sinking", 19);
    let mut loaded = GameSnapshot::load_validated(&bytes, 17, 18, "SINK.MAP")
        .unwrap()
        .sim;

    retain_process_state_for_load(
        &mut loaded.substrate.raw_cell_occupation,
        &mut loaded.session,
        &mut loaded.main_rng,
        &mut loaded.mapgen_rng,
        &mut loaded.resolved_terrain,
        &mut loaded.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );

    *loaded.resolved_terrain = (*sim.resolved_terrain).clone();
    loaded.restore_after_snapshot_load().unwrap();
    resolve_type_handles(&mut loaded.interner, &mut loaded.rule_handles, &rules);
    assert_eq!(loaded.state_hash(), expected_hash);
    assert!(
        loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .sinking
            .sound_edge_seen()
    );
    for frame in 1..=60 {
        sim.session.set_binary_frame_for_test(frame);
        loaded.session.set_binary_frame_for_test(frame);
        let terminal = sim.tick_ship_sinking(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            loaded.tick_ship_sinking(
                id,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            ),
            terminal
        );
        assert_eq!(loaded.state_hash(), sim.state_hash(), "frame {frame}");
        assert_eq!(
            rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng),
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            "frame {frame}"
        );
        if terminal {
            let hull = loaded.substrate.entities.get(id).unwrap();
            assert!(!hull.lifecycle.object_alive());
            assert!(hull.lifecycle.in_limbo());
            assert!(loaded.substrate.pending_delete.contains_object(&id));
            assert_eq!(loaded.houses[&hull.owner()].stats().units_lost(), 2);
            return;
        }
    }
    panic!("the restored retained hull must reach its terminal lifetime");
}

fn sections_ini(sections: &serde_json::Value) -> String {
    let mut text = String::new();
    for (section, entries) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in entries.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    text
}

#[test]
fn retained_health_one_ship_is_illegal_as_firer_and_target() {
    use crate::sim::combat::TargetKind;
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::combat::fire_error_world::FireSubject;
    use crate::sim::mission::concrete_effects::assign_target_commits;

    let (mut sim, _, target_id) = fixture(0);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=800\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let firer_id = sim.substrate.allocate_stable_id();
    let mut firer = GameEntity::test_default(firer_id, "TEST", "Russians", 112, 59);
    firer.set_type_ref_for_test(sim.interner.intern("TEST"));
    firer.set_owner_for_test(sim.interner.intern("Russians"));
    firer.lifecycle.set_in_limbo_for_test(false);
    firer.health.set_for_test(800);
    firer.position.set_z_for_test(2);
    firer.position.set_exact_z_leptons_for_test(Some(208));
    sim.substrate.entities.insert(firer);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let query = |sim: &Simulation| {
        FireSubject {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            voxel_anims: &sim.substrate.voxel_anims,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            alliances: &sim.house_alliances,
            active_wave_links: &sim.active_wave_links,
            houses: &sim.houses,
            terrain: sim.resolved_terrain.as_ref(),
            overlays: sim.overlay_grid.as_ref(),
            power_states: &sim.power_states,
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(firer_id).unwrap(),
            obj: rules.object("TEST").unwrap(),
            target: Some(TargetKind::Entity(target_id)),
            weapon_index: 0,
        }
        .fire_error(false)
    };
    assert_eq!(query(&sim), FireError::Illegal, "native target+3CD6FCBCD");
    assert!(!assign_target_commits(
        &sim.substrate.entities,
        sim.terrain_objects.objects(),
        Some(TargetKind::Entity(target_id))
    ));
    sim.substrate
        .entities
        .get_mut(target_id)
        .unwrap()
        .sinking
        .active = false;
    assert_eq!(
        query(&sim),
        FireError::Ok,
        "same Health1/Alive1 without sinking"
    );
    assert!(assign_target_commits(
        &sim.substrate.entities,
        sim.terrain_objects.objects(),
        Some(TargetKind::Entity(target_id))
    ));
    sim.substrate
        .entities
        .get_mut(firer_id)
        .unwrap()
        .sinking
        .active = true;
    assert_eq!(query(&sim), FireError::Illegal, "native firer+3CD6FC125");
}

#[test]
fn retained_ship_skips_process_but_keeps_its_head_and_runs_sinking_ai() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::{DriveCoord, TrackProgress};
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::movement::slope_transition;
    use crate::sim::world::techno_ai::ObjectAiCtx;

    let (mut sim, rules, id) = fixture(0);
    sim.session.set_binary_frame_for_test(1);
    let head = DriveCoord::cell(114, 59, 208);
    let hull = sim.substrate.entities.get_mut(id).unwrap();
    hull.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
    assert!(
        hull.locomotor
            .as_mut()
            .unwrap()
            .install_ship_state_for_test(Some(
                ShipLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
                    .with_track_valid_for_test(true)
                    .with_target_speed_fraction_for_test(SimFixed::from_num(1))
                    .with_track_for_test(TrackProgress::for_test(0, 0, false, 0))
            ))
    );
    slope_transition::snap_after_successful_unlimbo(hull, 5, 0);
    let slope_before = *slope_transition::state_for_entity(hull).unwrap();

    sim.stun(id, UninitContext::new(&rules));
    sim.advance_live_object_turn(id, &rules, &mut ObjectAiCtx::default())
        .unwrap();
    let hull = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        hull.locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
    assert_eq!(
        hull.locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track()
            .cursor(),
        0
    );
    assert_eq!(
        *slope_transition::state_for_entity(hull).unwrap(),
        slope_before
    );
    assert_eq!(position_world_coord(&hull.position).z, 203);
    assert_eq!((hull.position.rx(), hull.position.ry()), (113, 59));
    assert_eq!(hull.body_frame_counter.get(), 0);
    assert!(hull.sinking.sound_edge_seen());
}
