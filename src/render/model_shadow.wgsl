
struct ShadowDraw {
    clip: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> draw: ShadowDraw;

@vertex
fn vs_shadow(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return draw.clip * vec4<f32>(position, 1.0);
}

struct ShadowOut {
    @location(0) color: vec4<f32>,
    @location(1) index: u32,
}

@fragment
fn fs_shadow() -> ShadowOut {
    var out: ShadowOut;
    out.color = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    out.index = 1u;
    return out;
}
