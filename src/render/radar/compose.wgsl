
struct Params {
    offset: vec2i,
    size: vec2i,
    hd_origin: vec2i,
    hd_size: vec2i,
    plane_size: vec2u,
    hd_scale: u32,
    visibility: u32,
    revealed: u32,
    gap_fog: u32,
    dummy_flags: u32,
    pad: u32,
};
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var terrain: texture_2d<u32>;
@group(0) @binding(2) var cells: texture_2d<u32>;
@group(0) @binding(3) var plane: texture_2d<u32>;
@group(0) @binding(4) var hd_terrain: texture_2d<u32>;
@group(0) @binding(5) var hd_cells: texture_2d<u32>;
@group(1) @binding(0) var composite: texture_2d<u32>;

const SHROUD: u32 = 0xff000000u;

fn rgb565_bytes(word: u32) -> u32 {
    let red = ((word >> 11u) & 31u) << 3u;
    let green = ((word >> 5u) & 63u) << 2u;
    let blue = (word & 31u) << 3u;
    return red | (green << 8u) | (blue << 16u) | 0xff000000u;
}

const DUMMY_CELL: u32 = 0xffffffffu;
const NO_CELL: u32 = 0xfffffffeu;

fn cell_flags(cell: u32) -> u32 {
    if cell == DUMMY_CELL {
        return params.dummy_flags;
    }
    let at = vec2u(cell & 0xffffu, cell >> 16u);
    if all(at < params.plane_size) {
        return textureLoad(plane, vec2i(at), 0).r;
    }
    return 0u;
}

fn cell_pixel(word: u32, cells: vec2u) -> u32 {
    if params.visibility == 0u {
        return rgb565_bytes(word);
    }
    if params.visibility != 1u {
        return SHROUD;
    }
    let first = cell_flags(cells.x);
    var fogged = (first & params.gap_fog) != 0u;
    var open = (first & params.revealed) != 0u;
    if cells.y != NO_CELL {
        let next = cell_flags(cells.y);
        fogged = fogged && (next & params.gap_fog) != 0u;
        open = open || (next & params.revealed) != 0u;
    }
    if fogged {
        return rgb565_bytes((word >> 1u) & 0x7befu);
    }
    if open {
        return rgb565_bytes(word);
    }
    return SHROUD;
}

fn native_terrain(pixel: vec2i) -> u32 {
    let local = pixel - params.offset;
    if any(local < vec2i(0)) || any(local >= params.size) {
        return SHROUD;
    }
    return cell_pixel(textureLoad(terrain, local, 0).r, textureLoad(cells, local, 0).rg);
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4f(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_terrain(@builtin(position) position: vec4f) -> @location(0) u32 {
    return native_terrain(vec2i(position.xy));
}

struct StoreOutput {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) color: u32,
};

@vertex
fn vs_store(@builtin(vertex_index) vertex: u32, @location(0) store: vec2u) -> StoreOutput {
    let pixel = vec2f(f32(store.x & 0xffffu), f32(store.x >> 16u));
    let at = (pixel + vec2f(f32(vertex & 1u), f32(vertex >> 1u))) / APERTURE;
    var out: StoreOutput;
    out.position = vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
    out.color = store.y;
    return out;
}

@fragment
fn fs_store(input: StoreOutput) -> @location(0) u32 {
    return input.color;
}

fn presented(bytes: u32) -> vec4f {
    let rgba = vec4f(vec4u(bytes, bytes >> 8u, bytes >> 16u, bytes >> 24u) & vec4u(255u)) / 255.0;
    return vec4f(srgb_decode(rgba.rgb), rgba.a);
}

@fragment
fn fs_present(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return presented(textureLoad(composite, vec2i(position.xy), 0).r);
}

@fragment
fn fs_hd(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let native = pixel / i32(params.hd_scale);
    let stored = textureLoad(composite, native, 0).r;
    if stored != native_terrain(native) {
        return presented(stored);
    }
    let local = pixel - params.hd_origin;
    if any(local < vec2i(0)) || any(local >= params.hd_size) {
        return presented(SHROUD);
    }
    return presented(cell_pixel(textureLoad(hd_terrain, local, 0).r,
                                textureLoad(hd_cells, local, 0).rg));
}
