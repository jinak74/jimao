use super::*;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}

fn coord(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(integer(&value[0]), integer(&value[1]), integer(&value[2]))
}

fn bytes<const N: usize>(value: &Value) -> [u8; N] {
    let text = value.as_str().unwrap();
    assert_eq!(text.len(), N * 2);
    std::array::from_fn(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
}

fn bits64(value: &Value) -> NativeF64Bits {
    NativeF64Bits::from_bits(u64::from_le_bytes(bytes(value)))
}

fn context(input: &Value) -> WaveUpdateContext {
    WaveUpdateContext {
        owner_position: Some(coord(&input["source"])),
        owner_fire_coordinate: Some(coord(&input["source_flh"])),
        owner_current_target: Some(TargetKind::Entity(2)),
        target_position: Some(coord(&input["target_center"])),
        ares: None,
        target_is_unit: true,
        magnetic_range_leptons: None,
    }
}

fn edges(native: &Value) -> WaveEdgeGeometry {
    WaveEdgeGeometry {
        firer_a: coord(&native["corners"][0]),
        firer_b: coord(&native["corners"][1]),
        target_a: coord(&native["corners"][2]),
        target_b: coord(&native["corners"][3]),
    }
}

fn from_native(native: &Value) -> Wave {
    let mut wave = Wave::new_owned(
        integer(&native["wave_type"]) as u8,
        1,
        TargetKind::Entity(2),
        coord(&native["source"]),
        coord(&native["target"]),
    );
    wave.edge_geometry = edges(native);
    wave.direction_octant = integer(&native["direction"]);
    wave.lifetime = integer(&native["phase"]);
    wave.type3_cycle_count = integer(&native["restart"]);
    wave.fade_in = bits64(&native["front_f64_le_hex"]);
    wave.fade_out = bits64(&native["back_f64_le_hex"]);
    wave.active_geometry = native["active"].as_bool().unwrap();
    wave.decaying = native["decay"].as_bool().unwrap();
    wave.recorded_cells = native["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| WaveRecordedCell::real(integer(&cell[0]) as u16, integer(&cell[1]) as u16))
        .collect();
    wave
}

fn assert_state(wave: &Wave, native: &Value, alive: bool) {
    assert_eq!(wave.source, coord(&native["source"]));
    assert_eq!(wave.target, coord(&native["target"]));
    assert_eq!(wave.edge_geometry, edges(native));
    assert_eq!(wave.direction_octant, integer(&native["direction"]));
    assert_eq!(wave.lifetime, integer(&native["phase"]));
    assert_eq!(wave.type3_cycle_count, integer(&native["restart"]));
    assert_eq!(wave.fade_in, bits64(&native["front_f64_le_hex"]));
    assert_eq!(wave.fade_out, bits64(&native["back_f64_le_hex"]));
    assert_eq!(wave.active_geometry, native["active"].as_bool().unwrap());
    assert_eq!(wave.decaying, native["decay"].as_bool().unwrap());
    assert_eq!(alive, native["alive"].as_bool().unwrap());
    let cells = wave
        .recorded_cells
        .iter()
        .map(|cell| {
            let cell = cell.current_cell(None);
            [cell.rx, cell.ry]
        })
        .collect::<Vec<_>>();
    let expected_cells = native["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| [integer(&cell[0]), integer(&cell[1])])
        .collect::<Vec<_>>();
    assert_eq!(
        cells, expected_cells,
        "original UpdateCells pointer encounter order"
    );
    if alive {

        let camera = [0, crate::util::lepton::WORLD_ROW_BIAS_PX];
        let polygon = if wave.wave_type == 3 {
            wave.magnetic_draw_geometry(camera)
                .unwrap()
                .polygon
                .to_vec()
        } else {
            wave.sonic_draw_geometry(camera).unwrap().polygon.to_vec()
        };
        let expected = native["polygon"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| [integer(&point[0]), integer(&point[1])])
            .collect::<Vec<_>>();
        assert_eq!(
            polygon, expected,
            "original projected fade precedes drawing"
        );
    }
}

#[test]
fn jim_only_wave_construction_uses_the_true_square() {
    let source = ProjectileCoord::new(0, 0, 0);
    let target = ProjectileCoord::new(46_341, 46_341, 0);
    let wave = Wave::new(3, source, target);
    assert!(!wave.constructor_distance_is_live(false));
    assert!(wave.constructor_distance_is_live(true));
}
