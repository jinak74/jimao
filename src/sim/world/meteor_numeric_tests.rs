use super::*;
use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
use crate::sim::{
    anim_class::{AnimWorldCoord, anim_constructor_draws},
    rng::SimRng,
};
use crate::util::sha256::sha256_hex;

fn input_rng(row: &Value) -> SimRng {
    let seeded = SimRng::new(row["input"]["seed"].as_u64().unwrap());
    let mut hex = seeded.native_state_hex();
    for change in row["changes"].as_array().unwrap() {
        let index = change["index"].as_u64().unwrap() as usize;
        let bytes = (change["value"].as_u64().unwrap() as u32).to_le_bytes();
        let replacement: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let offset = (12 + index * 4) * 2;
        hex.replace_range(offset..offset + 8, &replacement);
    }
    assert_eq!(
        sha256_hex(hex.as_bytes()),
        row["expected"]["rng_before_sha256"].as_str().unwrap()
    );
    SimRng::from_native_state_hex_for_test(&hex)
}

fn construct(row: &Value) -> BounceState {
    let input = &row["input"];
    let exact = |name: &str| NativeF64Bits::from_bits(input[name].as_f64().unwrap().to_bits());
    let coord: [i32; 3] = std::array::from_fn(|i| input["coord"][i].as_i64().unwrap() as i32);
    let mut rng = input_rng(row);
    let body = {
        let rate = input["random_rate"]
            .as_array()
            .map(|values| format!("RandomRate={},{}\n", values[0], values[1]))
            .unwrap_or_default();
        let art = ArtRegistry::from_ini(&IniFile::from_str(&format!("[T]\nIsMeteor=yes\n{rate}")));
        let mut config = art.anim_runtime_config("T").unwrap().clone();
        config.elasticity = exact("elasticity");
        config.max_xy_vel = exact("max_xy");
        config.min_z_vel = exact("min_z");
        anim_constructor_draws(
            &config,
            AnimWorldCoord {
                x: coord[0],
                y: coord[1],
                z: coord[2],
            },
            &mut rng,
        )
        .unwrap()
        .bounce
        .unwrap()
    };
    assert_eq!(
        sha256_hex(rng.native_state_hex().as_bytes()),
        row["expected"]["rng_after_sha256"].as_str().unwrap()
    );
    body
}
