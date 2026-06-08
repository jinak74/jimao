
struct Params {
    origin: vec2f,
    scale: f32,
    sharp: f32,
};

@group(0) @binding(0) var t_source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4f {
    let x = f32((idx << 1u) & 2u);
    let y = f32(idx & 2u);
    return vec4f(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn texel(at: vec2i) -> vec4f {
    let last = vec2i(textureDimensions(t_source)) - 1;
    return textureLoad(t_source, clamp(at, vec2i(0), last), 0);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return scaled(position.xy);
}

fn scaled(position: vec2f) -> vec4f {
    let centre = (position - params.origin) / params.scale;
    if params.sharp != 0.0 {
        return texel(vec2i(floor(centre)));
    }
    if params.scale < 1.0 {
        let lo = (position - vec2f(0.5) - params.origin) / params.scale;
        let hi = (position + vec2f(0.5) - params.origin) / params.scale;
        var sum = vec4f(0.0);
        for (var y = i32(floor(lo.y)); y < i32(ceil(hi.y)); y += 1) {
            let wy = min(hi.y, f32(y + 1)) - max(lo.y, f32(y));
            for (var x = i32(floor(lo.x)); x < i32(ceil(hi.x)); x += 1) {
                let wx = min(hi.x, f32(x + 1)) - max(lo.x, f32(x));
                sum += texel(vec2i(x, y)) * (wx * wy);
            }
        }
        return sum * (params.scale * params.scale);
    }
    let half = 0.5 / params.scale;
    let first = floor(centre - half);
    let t = clamp((centre + half - (first + 1.0)) * params.scale, vec2f(0.0), vec2f(1.0));
    let at = vec2i(first);
    let top = mix(texel(at), texel(at + vec2i(1, 0)), t.x);
    let bottom = mix(texel(at + vec2i(0, 1)), texel(at + vec2i(1, 1)), t.x);
    return mix(top, bottom, t.y);
}
