use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::occupancy::CellListInsertion;
use crate::sim::world::Simulation;
use crate::sim::world::rng_state;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed dword")).unwrap()
}

pub(in crate::sim) fn state_from_native(sim: &mut Simulation, native: &Value) -> DisguiseRuntime {
    let type_id = native["type"]
        .as_str()
        .map(|name| sim.interner.intern(name));
    assert_eq!(native["house_pointer"], "0x0", "ordinary Mirage NULL house");
    DisguiseRuntime {
        disguised: native["disguised"] == 1,
        disguise_creation_frame: signed(&native["creation_frame"]) as u32,
        disguise_type: type_id,
        disguised_as_house: None,
        reveal_timer: CdTimer::from_raw(
            signed(&native["reveal_start"]),
            signed(&native["reveal_duration"]),
        ),

        blink_timer: CdTimer::default(),
    }
}

fn assert_state(sim: &Simulation, native: &Value, context: &str) {
    assert_entity_state(sim, 1, native, context);
}

pub(in crate::sim) fn assert_entity_state(
    sim: &Simulation,
    id: u64,
    native: &Value,
    context: &str,
) {
    let entity = sim.substrate.entities.get(id).unwrap();
    let state = entity
        .seldom
        .disguise
        .as_ref()
        .expect("Techno constructor state");
    assert_eq!(
        json!({
            "disguised": u8::from(state.is_disguised()),
            "creation_frame": state.creation_frame() as i32,
            "type": state.type_id().map(|id| sim.interner.resolve(id)),
            "null_house": state.house().is_none(),
            "reveal_start": state.reveal_timer().start_frame(),
            "reveal_duration": state.reveal_timer().duration(),
        }),
        json!({
            "disguised": native["disguised"],
            "creation_frame": native["creation_frame"],
            "type": native["type"],
            "null_house": native["house_pointer"] == "0x0",
            "reveal_start": native["reveal_start"],
            "reveal_duration": native["reveal_duration"],
        }),
        "{context}"
    );
}

fn fixture(row: &Value) -> Simulation {
    let mut sim = Simulation::new();
    assert_eq!(sim.substrate.allocate_stable_id(), 1);
    let owner = sim.interner.intern("Americans");
    let type_ref = sim.interner.intern("MGTK");
    let before = &row["before"];
    let [x, y, z] = std::array::from_fn(|i| signed(&before["xyz"][i]));
    let mut entity =
        GameEntity::test_default(1, "MGTK", "Americans", (x / 256) as u16, (y / 256) as u16);
    entity.set_owner_for_test(owner);
    entity.set_type_ref_for_test(type_ref);
    entity.set_category_for_test(EntityCategory::Unit);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(x % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(y % 256));
    entity.position.set_exact_z_leptons_for_test(Some(z));
    entity.health.set_for_test(signed(&before["health"]));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    entity.seldom.disguise = Some(state_from_native(&mut sim, before));
    let origin = (entity.position.rx(), entity.position.ry());
    sim.substrate.entities.insert(entity);
    let tile = row["input"]["tile_index"].as_i64().unwrap_or(0) as i32;
    let mut grid = test_grid(128, 128, |rx, ry| {
        let mut cell = test_flat_cell(rx, ry);
        if (rx, ry) == origin {
            cell.final_tile_index = tile;
        }
        cell
    });
    let base = row["input"]["bridge_base"].as_i64().unwrap_or(-1);
    grid.test_set_high_bridge_set_starts(u16::try_from(base).ok(), None);
    *sim.resolved_terrain = Some(grid);
    sim.session
        .set_binary_frame_for_test(signed(&row["frame"]) as u32);
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
    *sim.main_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
    sim
}

fn add_neighbor(
    sim: &mut Simulation,
    id: u64,
    cell: (u16, u16),
    owner: &str,
    category: EntityCategory,
    layer: MovementLayer,
) {
    assert_eq!(sim.substrate.allocate_stable_id(), id);
    let kind = if category == EntityCategory::Infantry {
        "E1"
    } else {
        "MTNK"
    };
    let mut entity = GameEntity::test_default(id, kind, owner, cell.0, cell.1);
    entity.set_owner_for_test(sim.interner.intern(owner));
    entity.set_type_ref_for_test(sim.interner.intern(kind));
    entity.set_category_for_test(category);
    sim.substrate.entities.insert(entity);
    sim.substrate.occupancy.add(
        cell.0,
        cell.1,
        id,
        layer,
        (category == EntityCategory::Infantry).then_some(2),
        CellListInsertion::PrependNonBuilding,
    );
}

fn assert_visit(sim: &mut Simulation, rules: &RuleSet, row: &Value) {
    let context = row["name"].as_str().unwrap();
    assert_state(sim, &row["before"], context);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_before"]["scenario"],
        "{context}: Scenario input"
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        row["rng_before"]["main"],
        "{context}: Main input"
    );
    sim.session
        .set_binary_frame_for_test(signed(&row["frame"]) as u32);
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        rules,
    )
    .expect("live Unit visit");
    assert_state(sim, &row["after"], context);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_after"]["scenario"],
        "{context}: entire Scenario continuation"
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        row["rng_after"]["main"],
        "{context}: entire Main continuation"
    );
}
