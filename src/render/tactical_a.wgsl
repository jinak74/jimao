@group(0) @binding(1) var tactical_a: texture_2d<f32>;

const ZOOM_BLOCK_SHIFT: f32 = 0.015625;

fn world_block_corner(world_rel: vec2f) -> vec2f {
    let snapped = floor(world_rel + vec2f(0.5, 0.5)) * camera.zoom;
    return select(snapped + vec2f(ZOOM_BLOCK_SHIFT), snapped, camera.zoom == 1.0);
}

fn block_world(position: vec2f) -> vec2f {
    return select((position - vec2f(ZOOM_BLOCK_SHIFT)) / camera.zoom, position, camera.zoom == 1.0);
}
@group(0) @binding(2) var<uniform> tactical_a_source: TacticalASource;
fn tactical_a_at(position: vec2f) -> u32 {
    if tactical_a_source.enabled == 0u { return 127u; }
    let pixel = vec2i(floor(block_world(position) + camera.camera_pos - tactical_a_source.origin));
    if any(pixel < vec2i(0)) || any(pixel >= vec2i(textureDimensions(tactical_a))) { return 127u; }
    let a = u32(round(textureLoad(tactical_a, pixel, 0).r * 255.0));
    return fog_lifted_a(a, tactical_a_source.fog_strength);
}
