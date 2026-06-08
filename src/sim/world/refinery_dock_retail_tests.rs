use crate::rules::mission_data::MissionType;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use serde_json::Value;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed32 receipt")).unwrap()
}

fn bytes<const N: usize>(value: &Value) -> [u8; N] {
    let encoded = value.as_str().expect("native memory hex");
    assert_eq!(encoded.len(), N * 2);
    std::array::from_fn(|i| u8::from_str_radix(&encoded[i * 2..i * 2 + 2], 16).unwrap())
}

fn double(value: &Value) -> f64 {
    f64::from_le_bytes(bytes(value))
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_riparius_and_vinifera_pay_on_separate_unload_gates() {
    use crate::rules::tiberium_type::TiberiumTypeId;
    use crate::sim::mission::{MissionId, MissionType};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP17T6.MAP")
    else {
        return;
    };
    let map = crate::map::map_file::MapFile::from_bytes(
        &crate::rules::retail_ini_fixture::retail_archive_bytes("XMP17T6.MAP").unwrap(),
    )
    .unwrap();
    let rules = retail.rules;
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let bounds = crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
        map.header.width as i32,
        map.header.local_left as i32,
        map.header.local_top as i32,
        map.header.local_width as i32,
        map.header.local_height as i32,
    );

    let sources: Vec<_> = [TiberiumTypeId(2), TiberiumTypeId(0)]
        .into_iter()
        .map(|kind| {
            let ty = rules.tiberium_types.get(kind).unwrap();
            assert_eq!(ty.value, 25);
            let source = map
                .overlays
                .iter()
                .find(|entry| {
                    bounds.contains_geometry_packed(i32::from(entry.rx), i32::from(entry.ry))
                        && overlays
                            .tiberium_type_for_overlay(&rules.tiberium_types, entry.overlay_id)
                            .unwrap()
                            == Some(kind)
                })
                .expect("stock map contains this native type inside LocalSize");
            source.overlay_id
        })
        .collect();
    let mut sim =
        super::refinery_dock_oracle_tests::world_with(&rules, &retail.processed_rules, |_| {});
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner,
            0,
            Some(owner),
            true,
            0,
            10,
        ));
    let refinery = sim
        .spawn_object("NAREFN", "Americans", 6, 9, 0, &rules)
        .unwrap();
    let miner = sim
        .spawn_object("HARV", "Americans", 15, 15, 0, &rules)
        .unwrap();
    for overlay in sources {

        sim.overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(15, 15, overlay, 5);
        sim.overlay_grid.as_mut().unwrap().recalculate_runtime_cell(
            sim.resolved_terrain.as_mut().unwrap(),
            &overlays,
            (15, 15),
        );
        for _ in 0..5 {
            assert!(crate::sim::miner::miner_system::harvest_ore_tick_for_test(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                &mut sim.dirty_cells,
                &rules,
                Some(&overlays),
                miner,
            ));
        }
    }
    assert_eq!(
        sim.substrate
            .entities
            .get(miner)
            .unwrap()
            .miner()
            .unwrap()
            .cargo()
            .len(),
        10
    );
    let source_cargo = sim
        .substrate
        .entities
        .get(miner)
        .unwrap()
        .miner()
        .unwrap()
        .cargo()
        .to_vec();
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "mixed native cargo", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;

    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        super::SnapshotProcessState::Live(&sim),
    );
    restored.restore_after_snapshot_load().unwrap();
    rebuild_caches_after_load(
        &mut restored.interner,
        &restored.terrain_objects,
        &mut restored.resolved_terrain,
        &restored.shared_cell_dummy,
        &mut restored.bridge_explosions,
        &mut restored.metallic_debris,
        &mut restored.terrain_speed_config,
        sim.resolved_terrain.as_ref().unwrap().clone(),
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .unwrap();
    sim = restored;
    assert_eq!(
        sim.substrate
            .entities
            .get(miner)
            .unwrap()
            .miner()
            .unwrap()
            .cargo(),
        source_cargo,
        "mixed hold survives save/load"
    );
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(miner, MissionId::from_known(MissionType::Unload), now)
        .unwrap();
    let entity = sim.substrate.entities.get_mut(miner).unwrap();
    entity.position.set_rx_for_test(9);
    entity.position.set_ry_for_test(10);
    entity.body_facing = crate::sim::movement::FacingClass::new(0x4000, 5);
    entity.seldom.radio_contacts.set_slot(0, refinery);
    entity.mission.set_handler_state(3);
    sim.substrate
        .update_miner(miner, |record| record.set_unload_active_for_test(true));
    sim.substrate
        .entities
        .get_mut(refinery)
        .unwrap()
        .seldom
        .radio_contacts
        .set_slot(0, miner);
    for (credits, remaining, score) in [(125, 5, 25), (250, 0, 50)] {
        sim.substrate
            .entities
            .get_mut(miner)
            .unwrap()
            .install_native_stage_fixture(crate::sim::stage::StageClass::from_native_fixture(
                i32::from(rules.general.harvester_dump_frames),
                0,
                crate::sim::timer::CdTimer::from_raw(-1, 0),
                1,
                1,
            ));
        crate::sim::miner::mission_unload(
            &mut sim,
            &rules,
            miner,
            &mut super::FrameEffects::default(),
        );
        assert_eq!(
            sim.houses[&owner].economy().credits(),
            credits,
            "one native type per gate"
        );

        if !rules.ares() {
            assert_eq!(sim.houses[&owner].economy().score(), score);
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(miner)
                .unwrap()
                .miner()
                .unwrap()
                .cargo()
                .len(),
            remaining
        );
        assert!(
            sim.substrate
                .entities
                .get(miner)
                .unwrap()
                .miner()
                .unwrap()
                .cargo()
                .iter()
                .all(|bale| bale.tiberium_type == TiberiumTypeId(2))
        );
    }
}

fn compare_frame_representation(actual: i32, native_minutes: f64, context: &str) {
    let native_frames = native_minutes * 900.0;
    assert!(
        native_frames >= 0.0,
        "{context}: bounded stock positive rate"
    );
    assert!(
        f64::from(actual) <= native_frames && native_frames < f64::from(actual) + 1.0,
        "{context}: {actual} frames does not represent native {native_minutes:?} minutes"
    );
}
