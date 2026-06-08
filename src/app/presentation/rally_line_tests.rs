use super::*;
use crate::app::presentation::frame::PresentationFrame;
use crate::sim::game_entity::GameEntity;
use serde_json::Value;

fn selected_for_row(row: &Value) -> Vec<u64> {
    row["input"]["selection_order"].as_array().map_or_else(
        || vec![10],
        |order| order.iter().map(|id| 10 + id.as_u64().unwrap()).collect(),
    )
}

pub(super) fn alpha_fixture([x, y]: [i32; 2], mode: &str) -> u8 {
    match mode {
        "clear" => 127,
        "black" => 0,
        _ => [0, 1, 63, 127, 255][((x / 9 + y / 7) % 5) as usize],
    }
}

fn point<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|i| value[i].as_i64().unwrap() as i32)
}

const NATIVE_RALLY_WORD: u16 = 0xF941;

fn composite(
    canvas: &mut [u16],
    strokes: &[SurfaceStroke],
    view: TacticalViewport,
    a: &impl Fn([i32; 2]) -> u8,
) {
    for stroke in strokes {
        stroke.for_each_rect(|[x, y, width, height]| {
            let [x, y] = [x - view.camera[0], y - view.camera[1]];
            for y in y..y + height {
                for x in x..x + width {
                    let zero = a([x, y]) == 0;
                    let stored = match stroke.gate() {
                        StoreGate::All => true,
                        StoreGate::ANonzero => !zero,
                        StoreGate::AZero => zero,
                    };
                    if stored {
                        canvas[(y * 160 + x) as usize] = stroke.word();
                    }
                }
            }
        });
    }
}

pub(super) fn assert_native_passes(
    actual: &[Vec<SurfaceStroke>; 2],
    row: &Value,
    view: TacticalViewport,
    a: impl Fn([i32; 2]) -> u8,
) {
    let mut canvas = vec![0x39E7; 160 * 120];
    for (index, pass) in actual.iter().enumerate() {
        composite(&mut canvas, pass, view, &a);
        let pixels: Vec<_> = canvas
            .iter()
            .enumerate()
            .filter(|(_, c)| **c != 0x39E7)
            .map(|(i, c)| [i as i32 % 160, i as i32 / 160, i32::from(*c)])
            .collect();
        let expected: Vec<[i32; 3]> = row["passes"][index]["pixels"]
            .as_array()
            .unwrap()
            .iter()
            .map(point)
            .collect();
        assert!(
            pixels == expected,
            "native producer {} pass {index}: actual/expected lengths {}/{}, first differing stores {:?}",
            row["input"],
            pixels.len(),
            expected.len(),
            pixels
                .iter()
                .zip(&expected)
                .find(|(actual, expected)| actual != expected)
        );
    }
}

fn projected_fixture(row: &Value, camera: [i32; 2]) -> ([Vec<SurfaceStroke>; 2], TacticalViewport) {
    let view = TacticalViewport {
        camera,
        clip: point(&row["clip"]),
    };
    let mut actual = [Vec::new(), Vec::new()];
    for rows in row["passes"][0]["clips"].as_array().unwrap().chunks(3) {
        let clip = &rows[0];
        let mut from = point(&clip["from_point"]);
        let mut to = point(&clip["to_point"]);
        from[1] -= 2;
        to[1] -= 2;
        let input = &row["input"];
        emit_rally_line(
            &mut actual,
            from,
            to,
            NATIVE_RALLY_WORD,
            input["frame"].as_u64().unwrap_or(0) as u32,
            view,
        );
    }
    (actual, view)
}

fn row_alpha(row: &Value) -> impl Fn([i32; 2]) -> u8 + '_ {
    |p| alpha_fixture(p, row["input"]["alpha"].as_str().unwrap_or("clear"))
}

fn simulation_fixture(row: &Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let factory = match input["factory"].as_i64().unwrap_or(40) {
        40 => "UnitType",
        16 => "InfantryType",
        _ => "none",
    };
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "[BuildingTypes]\n0=FACTORY\n[FACTORY]\nFactory={factory}\nUnitRepair={}\nCloning={}\n",
        input["unit_repair"].as_bool().unwrap_or(false),
        input["cloning"].as_bool().unwrap_or(false)
    )))
    .unwrap();
    let foundation = crate::rules::foundation::Foundation::from(format!(
        "{}x{}",
        row["foundation_size"][0], row["foundation_size"][1]
    ));
    (
        simulation_fixture_for_type(row, "FACTORY", &foundation, "Americans", 10),
        rules,
    )
}

fn simulation_fixture_for_type(
    row: &Value,
    type_name: &str,
    foundation: &crate::rules::foundation::Foundation,
    owner: &str,
    first_id: u64,
) -> Simulation {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::sim::components::DriveCoord;
    let input = &row["input"];
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default_of_category(
        first_id,
        type_name,
        owner,
        10,
        20,
        EntityCategory::Structure,
    );
    entity.set_type_ref_for_test(sim.intern(type_name));
    entity.set_owner_for_test(sim.intern(owner));
    entity
        .seldom
        .selection
        .set_selected_for_test(input["selected"].as_bool().unwrap_or(true));
    entity
        .lifecycle
        .set_object_alive_for_test(input["alive"].as_bool().unwrap_or(true));
    entity
        .seldom
        .type_facts
        .set_foundation_for_test(foundation.clone());
    let [tx, ty] = input.get("target_cell").map(point).unwrap_or([14, 20]);
    if !input["no_target"].as_bool().unwrap_or(false) {
        if let Some(target) = input.get("target_object") {
            let [x, y, z] = point(target);
            let target_id = first_id + 1;
            let mut target =
                GameEntity::test_default(target_id, "MTNK", owner, tx as u16, ty as u16);
            target.position.put_location(DriveCoord { x, y, z });
            target.set_type_ref_for_test(sim.intern("MTNK"));
            target.set_owner_for_test(sim.intern(owner));
            sim.entities_mut_for_test().insert(target);
            entity.set_archive_target(Some(TargetKind::Entity(target_id)));
        } else {
            entity.set_archive_target(Some(TargetKind::Cell(tx as u16, ty as u16)));
        }
    }
    let sources: Vec<_> = input["sources"].as_array().map_or_else(
        || vec![input.get("source").map(point).unwrap_or([2688, 5248, 0])],
        |sources| sources.iter().map(point).collect(),
    );
    for (index, [x, y, z]) in sources.into_iter().enumerate() {
        let mut factory = entity.clone();
        factory.set_stable_id_for_test(first_id + index as u64);
        factory.position.put_location(DriveCoord { x, y, z });
        let coords = crate::sim::movement::ground_pose::object_get_coords(&factory, None);
        let expected = if input.get("sources").is_some() {
            &row["source_coords"][index]
        } else {
            &row["source_coords"]
        };
        assert_eq!([coords.x, coords.y, coords.z], point::<3>(expected));
        sim.entities_mut_for_test().insert(factory);
    }
    let width = u16::try_from(tx + 1).unwrap().max(32);
    let height = u16::try_from(ty + 1).unwrap().max(32);
    let mut cells: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| ResolvedTerrainCell::clear_for_test(x, y)))
        .collect();
    let target = cells
        .iter_mut()
        .find(|c| i32::from(c.rx) == tx && i32::from(c.ry) == ty)
        .unwrap();
    target.level = input["level"].as_u64().unwrap_or(0) as u8;
    target.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
    target.has_bridge_deck = input["flags"].as_u64().unwrap_or(0) & 256 != 0;
    *sim.resolved_terrain_mut_for_test() =
        Some(ResolvedTerrainGrid::from_cells(width, height, cells).test_mark_decks_structural());
    sim.session_mut_for_test()
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap_or(0) as u32);
    sim
}

struct GpuCase {
    strokes: [Vec<SurfaceStroke>; 2],
    passes: Vec<(usize, Vec<[i32; 3]>)>,
    alpha: &'static str,
    input: &'static Value,
}
