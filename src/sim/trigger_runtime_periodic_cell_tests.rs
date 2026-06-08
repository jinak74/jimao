use super::tests::{event_ingress_fixture, install_event_ingress_map};
use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::trigger_runtime::dispatch::dispatch_airborne_cell_tag_event;
use crate::sim::trigger_runtime::dispatch::global_variables;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::dispatch::tag_dispatch_trace_for_test;
use crate::sim::trigger_runtime::events::register_live_trigger_event;
use crate::sim::world::UninitContext;
use crate::sim::world::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::rng_state;
use serde_json::Value;

#[test]
fn successful_load_discards_only_the_dummy_cell_tag_attachment() {
    use super::{TagEventInput, tests::spawn_event_ingress_unit};
    use crate::map::{cell_index::NativeCellIdentity, resolved_terrain::SharedCellDummy};
    use crate::sim::{snapshot::GameSnapshot, world::Simulation};
    use crate::util::save_codec;

    let (mut sim, rules, overlays, houses) = event_ingress_fixture();
    let actor = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (15, 15));
    install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nD=Country0,<none>,Dummy,0,1,1,1,0\nR=Country0,<none>,Real,0,1,1,1,0\n\
         [Events]\nD=2,4,0,0,13,0,1\nR=2,4,0,0,13,0,1\n\
         [Actions]\nD=1,28,0,7,0,0,0,0,A\nR=1,28,0,8,0,0,0,0,A\n\
         [Tags]\nDT=2,Dummy,D\nRT=2,Real,R\n[CellTags]\n99099=DT\n15015=RT\n",
    );
    let dummy = Simulation::trigger_cell_identity(&sim.resolved_terrain, (99, 99));
    let real = Simulation::trigger_cell_identity(&sim.resolved_terrain, (15, 15));
    assert_eq!(dummy, NativeCellIdentity::Dummy);
    assert_ne!(real, dummy);
    assert_eq!(sim.trigger_runtime.cell_tags.len(), 2);

    let triggers: Vec<_> = sim.trigger_runtime.trigger_order.clone();
    for trigger in triggers {
        assert!(!register_live_trigger_event(
            sim.buildup_bypass_active(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            &mut sim.trigger_runtime,
            trigger,
            TagEventInput {
                kind: 4,
                ..Default::default()
            },
            true,
            &rules,
        ));
        assert_ne!(sim.trigger_runtime.trigger(trigger).unwrap().completed, 0);
    }
    let terrain = sim.resolved_terrain.as_ref().unwrap().clone();
    let saved = GameSnapshot::save(&sim, 0, 0, "Dummy Cell Tag", 0);
    let mut loaded = GameSnapshot::load(&saved).unwrap().sim;
    let mut expected = loaded.trigger_runtime.clone();
    assert!(expected.cell_tags.remove(&dummy).is_some());
    let rng = rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng);
    let pending = save_codec::serialize(&loaded.substrate.pending_delete).unwrap();

    loaded.bind_shared_cell_dummy(SharedCellDummy::fresh());
    reconstruct_cellclass_dummy_for_map_resize(
        &mut loaded.substrate.raw_cell_occupation,
        &mut loaded.substrate.base_reservations,
        loaded.resolved_terrain.as_ref(),
        &loaded.shared_cell_dummy,
        &mut loaded.trigger_runtime,
    );
    assert!(!loaded.trigger_runtime.cell_tags.contains_key(&dummy));
    assert_eq!(
        save_codec::serialize(&loaded.trigger_runtime).unwrap(),
        save_codec::serialize(&expected).unwrap(),
        "real attachments, Tag refs, definitions, timers and registry state survive",
    );
    assert_eq!(
        rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng),
        rng
    );
    assert_eq!(
        save_codec::serialize(&loaded.substrate.pending_delete).unwrap(),
        pending
    );
    loaded.restore_after_snapshot_load().unwrap();
    loaded.rebuild_caches_after_load(
        terrain,
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    loaded
        .restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .unwrap();
    assert_eq!(
        loaded.trigger_runtime.cell_tags[&real],
        expected.cell_tags[&real]
    );
    loaded.session.set_binary_frame_for_test(15);
    loaded.dispatch_foot_cell_tag_events(actor, UninitContext::new(&rules));
    assert!(
        global_variables(&loaded.trigger_runtime)[8],
        "the real Cell still dispatches after load"
    );
    assert!(!global_variables(&loaded.trigger_runtime)[7]);
}

#[test]
fn ground_foot_and_buildings_do_not_enter_the_periodic_flight_path() {

    for (category, z) in [
        (EntityCategory::Unit, 0),
        (EntityCategory::Infantry, 0),
        (EntityCategory::Aircraft, 0),
        (EntityCategory::Structure, 500),
    ] {
        let (mut sim, rules, _, houses) = event_ingress_fixture();
        let id = sim.substrate.allocate_stable_id();
        let mut actor =
            GameEntity::test_default_of_category(id, "TAGUNIT", "House0", 15, 15, category);
        actor.set_owner_for_test(houses[0]);
        actor.lifecycle.set_cell_marked_for_test(true);
        actor.position.set_exact_z_leptons_for_test(Some(z));
        sim.substrate.entities.insert(actor);
        install_event_ingress_map(
            &mut sim,
            &rules,
            "[Triggers]\nAIR=Country0,<none>,Air,0,1,1,1,0\n[Events]\nAIR=1,59,0,-1\n\
             [Actions]\nAIR=1,28,0,7,0,0,0,0,A\n[Tags]\nAIR_TAG=2,Air,AIR\n[CellTags]\n15015=AIR_TAG\n",
        );
        sim.session.set_binary_frame_for_test(16);
        dispatch_airborne_cell_tag_event(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            &sim.trigger_runtime,
            sim.session.binary_frame(),
            id,
            UninitContext::new(&rules),
        );
        sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
        assert!(tag_dispatch_trace_for_test(&sim.trigger_runtime).is_empty());
        assert!(!global_variables(&sim.trigger_runtime)[7]);
    }
}
