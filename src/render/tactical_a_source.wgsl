struct TacticalASource { origin: vec2f, enabled: u32, fog_strength: u32 };
fn fog_lifted_a(a: u32, strength: u32) -> u32 {
    if strength == 1000u { return a; }
    let delta = i32(a) - 127;
    return u32(clamp(127 + delta * i32(strength) / 1000, 0, 255));
}
