use super::{ResolvedBounceTerrain, fixture, fixture_rules};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::sim::bounce::{BounceOutcome, BounceState};
use crate::sim::world::sim_combat_commit::receive_own_health_c4;
use crate::sim::world::sim_object_admission::emit_debris_voxel;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use serde_json::Value;

fn native_body(hex: &str) -> BounceState {
    let bytes: Vec<_> = hex
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(bytes.len(), 0x50);
    let double = |offset| {
        NativeF64Bits::from_bits(u64::from_le_bytes(
            bytes[offset..offset + 8].try_into().unwrap(),
        ))
    };
    let float = |offset| {
        NativeF32Bits::from_bits(u32::from_le_bytes(
            bytes[offset..offset + 4].try_into().unwrap(),
        ))
    };
    BounceState::from_native_for_test(
        double(0),
        double(8),
        double(0x10),
        std::array::from_fn(|i| float(0x18 + i * 4)),
        std::array::from_fn(|i| float(0x24 + i * 4)),
        std::array::from_fn(|i| float(0x30 + i * 4)),
        std::array::from_fn(|i| float(0x40 + i * 4)),
    )
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_hills_harv_death_admits_a_cliff_tyre_and_retires_its_display() {
    use crate::sim::world::Simulation;
    let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };

    let mut loaded = crate::headless_scenario::load(&root, "Hills.mmx", 17).unwrap();
    let terrain = loaded.runtime.simulation.resolved_terrain.take().unwrap();
    for (x, tile, level) in [(102, 505, 2), (103, 49, 6)] {
        let cell = terrain.cell(x, 63).unwrap();
        assert_eq!(
            (
                cell.source_tile_index,
                cell.source_sub_tile,
                cell.level,
                cell.slope_type
            ),
            (tile, 0, level, 0)
        );
    }
    let rules = &loaded.runtime.resources.rules;

    let mut sim = Simulation::with_seed(46);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        terrain,
    );
    let miner = sim.substrate.allocate_stable_id();
    sim.substrate
        .entities
        .insert(crate::sim::game_entity::GameEntity::test_default(
            miner,
            "HARV",
            "Americans",
            102,
            63,
        ));
    *sim.interner = crate::sim::intern::test_interner();
    assert!(matches!(
        sim.reveal(miner),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    let source = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(miner).unwrap().position,
    );
    assert_eq!((source.x, source.y, source.z), (26240, 16256, 208));
    receive_own_health_c4(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &mut sim.interner,
        miner,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    let ids = sim.voxel_anims().ids();
    assert!(!ids.is_empty(), "stock HARV death must admit its TIREs");
    let air = crate::sim::world::display_layers::DisplayLayer::AIR;
    for &id in &ids {
        assert!(sim.live_object_order_snapshot().contains(&id));
        assert!(sim.display_layers().members(air).contains(&id));
    }
    let mut reflected_at_selected_cliff = false;
    for _ in 1..=151 {
        for &id in &ids {
            let before = sim
                .voxel_anims()
                .get(id)
                .map(|piece| piece.bounce().clone());
            sim.visit_voxel_anim(id, rules, &mut crate::sim::world::FrameEffects::default())
                .unwrap();
            sim.process_pending_delete_with(
                rules,
                &mut crate::sim::world::FrameEffects::default(),
                1,
                sim.session().started(),
            );
            if let (Some(before), Some(after)) = (before, sim.voxel_anims().get(id)) {
                let coord = before.position_leptons();
                reflected_at_selected_cliff |= coord.x / 256 == 102
                    && coord.y / 256 == 63
                    && before.position() == after.bounce().position()
                    && f32::from_bits(before.velocity()[0].bits()) > 0.0
                    && f32::from_bits(after.bounce().velocity()[0].bits()) < 0.0;
            }
        }
    }
    assert!(
        reflected_at_selected_cliff,
        "no naturally launched HARV tyre reflected at the selected Hills cliff"
    );
    assert!(
        sim.voxel_anims().is_empty(),
        "debris outlived its host duration"
    );
    for id in ids {
        assert!(!sim.live_object_order_snapshot().contains(&id));
        assert!(!sim.display_layers().members(air).contains(&id));
    }
}
