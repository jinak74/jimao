use super::*;
use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::particle_type::ParticleTypeId;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::snapshot::GameSnapshot;
use serde_json::Value;

fn rules(data: &Value, input: &Value) -> RuleSet {
    super::super::native_fixture::rules_from_layers(
        &data["physical_layers"],
        input,
        "[Particles]\n0=SmallGreySmoke\n1=LargeGreySmoke\n[ParticleSystems]\n0=SmallGreySSys\n1=BigGreySmokeSys\n",
    )
}
fn bits(value: &Value) -> NativeF32Bits {
    NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
}
fn coords(value: &Value) -> IVec3 {
    IVec3::from_array(serde_json::from_value(value.clone()).unwrap())
}
fn particle_type(rules: &RuleSet, value: &Value) -> ParticleTypeId {
    rules.p_type_id_by_name(value.as_str().unwrap()).unwrap()
}
fn sim(bridge: bool) -> Simulation {
    let mut sim = Simulation::new();
    *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(1000));
    let cells = (0..64)
        .flat_map(|y| {
            (0..64).map(move |x| {
                let mut cell = test_flat_cell(x, y);
                if bridge && x == 44 && y == 48 {
                    cell.bridge_facts = BridgeCellFacts {
                        raw_flags: BRIDGE_FLAG_STRUCTURAL,
                        ..BridgeCellFacts::default()
                    };
                }
                cell
            })
        })
        .collect();
    *sim.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(64, 64, cells));
    sim
}
fn adopt_rng(sim: &mut Simulation, case: &Value) {
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(case["scenario_before"].as_str().unwrap());
}
fn assert_particle(p: &Particle, expected: &Value) {
    assert_eq!(
        p.native_unique_id(),
        expected["native_id"].as_i64().unwrap() as i32
    );
    assert_eq!(p.coords, coords(&expected["coords"]));
    assert_eq!(
        p.lifetime_remaining as u16,
        expected["remaining_ec"].as_u64().unwrap() as u16
    );
    assert_eq!(p.velocity(), bits(&expected["velocity_bits"]));
    assert_eq!(p.animation_state, expected["state"].as_u64().unwrap() as u8);
    assert_eq!(
        p.translucency,
        expected["translucency"].as_u64().unwrap() as u8
    );
    assert_eq!(
        [p.drift_x, p.drift_y, p.drift_z],
        serde_json::from_value::<[i32; 3]>(expected["drift"].clone()).unwrap()
    );
    assert_eq!(p.marked_for_deletion, expected["marked"].as_bool().unwrap());
}
fn declared_particle(sim: &mut Simulation, rules: &RuleSet, before: &Value) -> Particle {
    let mut p = Particle::test_fixture(
        particle_type(rules, &before["type"]),
        coords(&before["coords"]),
    );
    p.stable_id = sim.substrate.allocate_stable_id();
    p.native_unique_id = before["native_id"].as_i64().unwrap() as i32;
    p.lifetime_remaining = before["remaining_ec"].as_u64().unwrap() as i16;
    p.velocity = bits(&before["velocity_bits"]);
    p.animation_state = before["state"].as_u64().unwrap() as u8;
    p.translucency = before["translucency"].as_u64().unwrap() as u8;
    let drift: [i32; 3] = serde_json::from_value(before["drift"].clone()).unwrap();
    [p.drift_x, p.drift_y, p.drift_z] = drift;
    p.marked_for_deletion = before["marked"].as_bool().unwrap();
    p.state_ai_advance = rules.particle_type(p.type_id).state_ai_advance;
    Simulation::reveal_particle(&mut sim.substrate, p.stable_id());
    p
}

fn install_system(
    sim: &mut Simulation,
    rules: &RuleSet,
    input: &Value,
    before: &Value,
) -> (u64, Option<u64>) {
    let owner = if input["owner"] == true {
        let stable = sim.substrate.allocate_stable_id();
        let house = sim.interner.intern("Neutral");
        let ty = sim.interner.intern("FixtureBuilding");
        let category = match input["owner_kind"].as_str().unwrap_or("building") {
            "unit" => EntityCategory::Unit,
            "infantry" => EntityCategory::Infantry,
            "aircraft" => EntityCategory::Aircraft,
            _ => EntityCategory::Structure,
        };
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            stable,
            44,
            48,
            0,
            0,
            house,
            Health::new(255),
            ty,
            category,
            0,
            0,
            false,
        );
        if !input["owner_coords"].is_null() {
            let c = coords(&input["owner_coords"]);
            entity
                .position
                .put_location(crate::sim::components::DriveCoord {
                    x: c.x,
                    y: c.y,
                    z: c.z,
                });
            if category == EntityCategory::Structure {
                entity
                    .seldom
                    .type_facts
                    .set_foundation_for_test("2x2".into());
            }
        }
        sim.substrate.entities.insert(entity);
        Some(stable)
    } else {
        None
    };
    let ty = rules
        .ps_type_id_by_name(input["system_type"].as_str().unwrap_or("SmallGreySSys"))
        .unwrap();
    let id = spawn_particle_system(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.resolved_terrain.as_ref(),
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        ty,
        coords(&before["coords"]),
        None,
        owner,
        IVec3::ZERO,
        None,
        rules,
    )
    .unwrap();
    let mut system = sim.substrate.particle_systems.take_for_tick(id).unwrap();
    system.native_unique_id = before["native_id"].as_i64().unwrap() as i32;
    system.spawn_timer = bits(&before["accumulator_bits"]);
    system.lifetime = before["lifetime"].as_i64().unwrap() as i32;
    system.done_spawning = before["done"].as_bool().unwrap();
    for row in before["particles"].as_array().unwrap() {
        system.particles.push(declared_particle(sim, rules, row));
    }
    let cursor = system
        .particles
        .iter()
        .map(Particle::native_unique_id)
        .chain([system.native_unique_id()])
        .max()
        .unwrap() as u32;
    *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(cursor));
    sim.substrate.particle_systems.reinsert_after_tick(system);
    if let Some(owner) = owner {
        sim.substrate
            .entities
            .get_mut(owner)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .set_for_test(Some(id));
        if !input["moved_owner_coords"].is_null() {
            let c = coords(&input["moved_owner_coords"]);
            sim.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .position
                .put_location(crate::sim::components::DriveCoord {
                    x: c.x,
                    y: c.y,
                    z: c.z,
                });
        }
    }
    (id, owner)
}

fn assert_system(sim: &Simulation, id: u64, owner: Option<u64>, expected: &Value) {
    let sys = sim.particle_systems().get(id).unwrap();
    assert_eq!(sys.spawn_timer(), bits(&expected["accumulator_bits"]));
    assert_eq!(sys.coords, coords(&expected["coords"]));
    assert_eq!(sys.alive(), expected["alive"].as_bool().unwrap());
    assert_eq!(sys.in_limbo(), expected["limbo"].as_bool().unwrap());
    assert_eq!(sys.done_spawning, expected["done"].as_bool().unwrap());
    assert_eq!(sys.lifetime, expected["lifetime"].as_i64().unwrap() as i32);
    let particles = expected["particles"].as_array().unwrap();
    assert_eq!(sys.particles.len(), particles.len());
    for (p, row) in sys.particles.iter().zip(particles) {
        assert_particle(p, row);

        assert_eq!(
            sim.substrate
                .display
                .layer_of(p.stable_id())
                .unwrap()
                .index(),
            3
        );
    }
    if let Some(owner) = owner {
        assert_eq!(
            sim.substrate
                .entities
                .get(owner)
                .unwrap()
                .seldom
                .damage_smoke_system_id
                .system()
                == Some(id),
            expected["owner_has_smoke"].as_bool().unwrap()
        );
    }
}
