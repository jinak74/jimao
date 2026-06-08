use super::*;
use serde_json::Value;

pub(crate) fn integer(v: &Value) -> i32 {
    v.as_i64().unwrap().try_into().unwrap()
}
pub(crate) fn array<const N: usize>(v: &Value) -> [i32; N] {
    std::array::from_fn(|i| integer(&v[i]))
}
pub(crate) fn coord(v: &Value) -> ProjectileCoord {
    let [x, y, z] = array(v);
    ProjectileCoord::new(x, y, z)
}
pub(crate) fn bits(v: &Value) -> u64 {
    let text = v.as_str().unwrap();
    let bytes = std::array::from_fn(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap());
    u64::from_le_bytes(bytes)
}
pub(crate) fn birth(v: &Value) -> RadiationBeamBirth {
    RadiationBeamBirth {
        frame: 200,
        from: coord(&v["source"]),
        to: coord(&v["target"]),
        z_adjust: integer(&v["z_adjust"]),
        color: array::<3>(&v["rgb"]).map(|v| v.try_into().unwrap()),
        house: None,
        house_color: crate::sim::combat::radiation_beam::BeamHouseColor::None,
        duration: integer(&v["duration"]),
        amplitude: NativeF64Bits::from_bits(bits(&v["amplitude_f64_le_hex"])),
        eruption: false,
    }
}
pub(crate) fn viewport(row: &Value) -> SurfaceLineViewport {
    let mut camera: [i32; 2] = array(&row["viewport"]["camera"]);
    camera[1] += 15;
    SurfaceLineViewport {
        camera,
        clip: array(&row["viewport"]["clip"]),
        z_origin_y: 0,
        zoom: 1.0,
    }
}
pub(crate) fn lines(row: &Value) -> Vec<SurfaceLine> {
    let birth = birth(&row["supplied_birth"]);
    let geometry = BeamGeometry::new(birth.from, birth.to);
    let mut lines = Vec::new();
    geometry.lines(
        birth,
        integer(&row["before_progress"]),
        10,
        viewport(row),
        |line| lines.push(line),
    );
    lines
}
