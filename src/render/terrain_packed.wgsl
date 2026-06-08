struct Params {
    rect: vec4u,
    selector: u32,
    warp: u32,
    reads_depth: u32,
    zoom: f32,
};
@group(0) @binding(0) var old_words: texture_2d<u32>;
@group(0) @binding(1) var old_depth: texture_2d<f32>;
@group(0) @binding(2) var source_words: texture_2d<u32>;
@group(0) @binding(3) var candidates: texture_2d<f32>;
@group(0) @binding(4) var<uniform> params: Params;

fn admitted(p: vec2u) -> bool {
    return (textureLoad(source_words, vec2i(p), 0).r & 0x10000u) != 0u
        && (params.reads_depth == 0u || i32(textureLoad(candidates, vec2i(p), 0).r) < decoded_native_z(textureLoad(old_depth, vec2i(p), 0).r));
}
fn blend(source: u32, destination: u32) -> u32 {
    let selector = params.selector & 6u;
    if selector == 0u {
        if (params.selector & 1u) != 0u { return native_half_word(destination); }
        return source;
    }
    if selector == 4u {
        return (native_half_word(source) + native_half_word(destination)) & 0xffffu;
    }
    let s = (source >> 2u) & 0x39e7u;
    let d = (destination >> 2u) & 0x39e7u;
    return select(s + d * 3u, s * 3u + d, selector == 2u) & 0xffffu;
}
fn warp_words(y: u32) -> u32 {
    if params.warp == 0u { return 0u; }
    let row = (y ^ (params.warp >> 1u)) & 1u;
    return (row << 1u) | (row ^ (params.warp & 1u));
}
fn snapshot_word(p: vec2u) -> u32 {
    var x = p.x + warp_words(p.y);
    if params.warp != 0u && params.zoom != 1.0 {
        let centre = vec2f(p) + vec2f(0.5);
        let row = u32(floor(centre.y / params.zoom));
        x = u32(floor(centre.x + f32(warp_words(row)) * params.zoom));
    }
    x = min(x, textureDimensions(old_words).x - 1u);
    let destination = textureLoad(old_words, vec2u(x, p.y), 0).r;
    return blend(textureLoad(source_words, vec2i(p), 0).r & 0xffffu, destination);
}
@vertex
fn vs_main(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let p = array<vec2f, 3>(vec2f(-1.0,-1.0),vec2f(3.0,-1.0),vec2f(-1.0,3.0));
    return vec4f(p[vertex],0.0,1.0);
}
struct Resolve { @location(0) color: vec4f, @builtin(frag_depth) depth: f32 };
@fragment
fn fs_resolve(@builtin(position) position: vec4f) -> Resolve {
    let p = vec2u(position.xy);
    if !admitted(p) { discard; }
    return Resolve(vec4f(retail_linear(snapshot_word(p)),1.0), stored_native_depth(i32(textureLoad(candidates,vec2i(p),0).r)));
}
struct Clear { @location(0) word: u32, @location(1) candidate: f32 };
@fragment
fn fs_clear() -> Clear { return Clear(0u,0.0); }
