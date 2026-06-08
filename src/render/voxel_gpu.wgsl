
struct Draw {
    origin: u32,
    s0: u32,
    s1: u32,
    s2: u32,
    dx: i32,
    dy: i32,
    nx: u32,
    ny: u32,
    flags: u32,
    sequence: u32,
    vpl_rows: u32,
    pad: u32,
    crop: vec4i,
    page: vec4i,
    pages: array<vec4u, 16>,
};

const MIRROR_X: u32 = 1u;
const MIRROR_Y: u32 = 2u;
const REVERSE: u32 = 4u;
const LIT: u32 = 8u;

@group(0) @binding(0) var<uniform> draw: Draw;
@group(0) @binding(1) var vpl: texture_2d<u32>;
@group(1) @binding(0) var skips: texture_2d<u32>;

struct Store {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) index: u32,
};

fn pair(x: i32, y: i32) -> u32 {
    return (bitcast<u32>(x) & 0xffffu) | (bitcast<u32>(y) << 16u);
}

fn skip_at(index: u32) -> u32 {
    let width = textureDimensions(skips).x;
    return textureLoad(skips, vec2u(index % width, index / width), 0).r;
}

fn lighting_page(normal: u32) -> u32 {
    let word = draw.pages[normal >> 4u][(normal >> 2u) & 3u];
    return (word >> ((normal & 3u) * 8u)) & 255u;
}

fn place(pixel: vec2i, depth: f32, index: u32) -> Store {
    var out: Store;
    out.index = index;
    let local = pixel - draw.crop.xy;
    if any(local < vec2i(0)) || any(local >= draw.crop.zw) {
        out.position = vec4f(-2.0, -2.0, 0.0, 1.0);
        return out;
    }
    let at = (vec2f(draw.page.xy + local) + 0.5) / vec2f(draw.page.zw);
    out.position = vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, depth, 1.0);
    return out;
}

@vertex
fn vs_paint(@location(0) voxel: vec3u) -> Store {
    let color = (voxel.x >> 16u) & 255u;
    let normal = voxel.x >> 24u;
    let up = voxel.y & 255u;
    let count = (voxel.y >> 8u) & 255u;
    let run = (voxel.y >> 16u) & 255u;
    let runs = voxel.y >> 24u;
    var x = voxel.x & 255u;
    var y = (voxel.x >> 8u) & 255u;
    if (draw.flags & MIRROR_X) != 0u {
        x = draw.nx - 1u - x;
    }
    if (draw.flags & MIRROR_Y) != 0u {
        y = draw.ny - 1u - y;
    }
    var cursor = draw.origin + y * draw.s1 + x * draw.s0;
    var step = up;
    var first = 0u;
    var last = run + 1u;
    if (draw.flags & REVERSE) != 0u {
        step = count - 1u - up;
        first = run + 1u;
        last = runs;
    }
    for (var i = first; i < last; i++) {
        let skip = i32(skip_at(voxel.z + i));
        cursor += pair(skip * draw.dx, skip * draw.dy);
    }
    cursor += step * draw.s2;
    var index = color;
    if (draw.flags & LIT) != 0u {
        let row = min(lighting_page(normal), draw.vpl_rows - 1u);
        index = textureLoad(vpl, vec2u(color, row), 0).r;
    }
    let order = draw.sequence + (y * draw.nx + x) * 256u + step + 1u;
    let pixel = vec2i(i32((cursor >> 8u) & 255u), i32(cursor >> 24u));
    return place(pixel, f32(order) / 16777216.0, index);
}

@vertex
fn vs_buffered(@builtin(vertex_index) second: u32, @builtin(instance_index) instance: u32,
               @location(0) store: u32) -> Store {
    let address = (store & 65535u) + second;
    let pixel = vec2i(i32(address & 255u), i32(address >> 8u));
    return place(pixel, f32(instance + 1u) / 16777216.0, (store >> 16u) & 255u);
}

@vertex
fn vs_stencil(@builtin(vertex_index) second: u32, @location(0) column: u32) -> Store {
    let x = column & 255u;
    let y = column >> 8u;
    let word_x = (draw.origin + y * draw.s1 + x * draw.s0) & 0xffffu;
    let word_y = ((draw.origin >> 16u) + y * (draw.s1 >> 16u) + x * (draw.s0 >> 16u)) & 0xffffu;
    let address = ((word_x >> 8u) | (word_y & 0xff00u)) + second;
    return place(vec2i(i32(address & 255u), i32(address >> 8u)), 0.0, 1u);
}

@vertex
fn vs_clear(@builtin(vertex_index) vertex: u32) -> Store {
    let corner = vec2i(i32(vertex & 1u), i32(vertex >> 1u));
    let end = min(draw.page.xy + draw.crop.zw + PADDING, draw.page.zw);
    let at = vec2f(draw.page.xy + corner * (end - draw.page.xy)) / vec2f(draw.page.zw);
    var out: Store;
    out.position = vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
    out.index = 0u;
    return out;
}

@fragment
fn fs_store(input: Store) -> @location(0) u32 {
    return input.index;
}
