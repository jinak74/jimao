
struct Camera {
    screen_size: vec2f,
    camera_pos: vec2f,
    zoom: f32,
    world_origin_y: f32,
    world_height: f32,
    pad0: f32,
    native_z_origin_y: f32,
    native_z_pan: f32,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct Piece {
    @location(0) a: vec2i,
    @location(1) b: vec2i,
    @location(2) word: u32,
    @location(3) style: u32,
    @location(4) first: u32,
};

struct Store {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) word: u32,
    @location(1) @interpolate(flat) gate: u32,
};

const STROKE_BACKWARDS: u32 = 1048576u;
const STROKE_RECT: u32 = 8388608u;

struct Walked {
    lit: bool,
    pixel: vec2i,
};

fn walked_pixel(piece: Piece, k: u32) -> Walked {
    var out = Walked(false, piece.a);
    if (piece.style & STROKE_RECT) != 0u {
        let width = u32(piece.b.x);
        if k >= width * u32(piece.b.y) {
            return out;
        }
        out.pixel = piece.a + vec2i(i32(k % width), i32(k / width));
        out.lit = true;
        return out;
    }
    let dx = piece.b.x - piece.a.x;
    let dy = abs(piece.b.y - piece.a.y);
    let major = max(dx, dy);
    let minor = min(dx, dy);
    var count = major;
    if dx == 0 || dy == 0 {
        count = major + 1;
    }
    if i32(k) >= count {
        return out;
    }
    let start = (piece.style >> 16u) & 15u;
    var phase = (start + k) & 15u;
    if (piece.style & STROKE_BACKWARDS) != 0u {
        phase = (start + 16u - (k & 15u)) & 15u;
    }
    if (piece.style & (1u << phase)) == 0u {
        return out;
    }
    var across = 0;
    if major > 0 {
        across = (2 * minor * i32(k) + major - 1) / (2 * major);
    }
    var y_step = 1;
    if piece.a.y > piece.b.y {
        y_step = -1;
    }
    if dx > dy {
        out.pixel = piece.a + vec2i(i32(k), y_step * across);
    } else {
        out.pixel = piece.a + vec2i(across, y_step * i32(k));
    }
    out.lit = true;
    return out;
}

fn target_clip(at: vec2f) -> vec4f {
    return vec4f(
        at.x / camera.screen_size.x * 2.0 - 1.0,
        1.0 - at.y / camera.screen_size.y * 2.0,
        0.0,
        1.0,
    );
}

@vertex
fn vs_stroke(@builtin(vertex_index) index: u32, piece: Piece) -> Store {
    var out: Store;
    out.word = piece.word;
    out.gate = (piece.style >> 21u) & 3u;
    out.position = vec4f(-2.0, -2.0, 0.0, 1.0);
    let walked = walked_pixel(piece, piece.first + index);
    if !walked.lit {
        return out;
    }
    let at = vec2f(walked.pixel) - camera.camera_pos + vec2f(0.5);
    out.position = target_clip(at);
    return out;
}

@vertex
fn vs_stroke_block(@builtin(vertex_index) index: u32, piece: Piece) -> Store {
    var out: Store;
    out.word = piece.word;
    out.gate = (piece.style >> 21u) & 3u;
    out.position = vec4f(-2.0, -2.0, 0.0, 1.0);
    let walked = walked_pixel(piece, piece.first + index / 6u);
    if !walked.lit {
        return out;
    }
    let corner_index = index % 6u;
    var corner = vec2f(0.0, 0.0);
    if corner_index == 1u || corner_index == 4u {
        corner = vec2f(1.0, 0.0);
    } else if corner_index == 2u || corner_index == 3u {
        corner = vec2f(0.0, 1.0);
    } else if corner_index == 5u {
        corner = vec2f(1.0, 1.0);
    }
    let block = floor(vec2f(walked.pixel) - camera.camera_pos + vec2f(0.5));
    out.position = target_clip(world_block_corner(block + corner));
    return out;
}

@fragment
fn fs_stroke(input: Store) -> @location(0) vec4f {
    let a = tactical_a_at(input.position.xy);
    if (input.gate == 1u && a == 0u) || (input.gate == 2u && a != 0u) {
        discard;
    }
    return vec4f(retail_linear(input.word), 1.0);
}
