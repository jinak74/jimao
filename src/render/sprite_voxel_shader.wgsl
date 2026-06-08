
struct Camera {
    screen_size: vec2f,
    camera_pos: vec2f,
    zoom: f32,
    world_origin_y: f32,
    world_height: f32,
    pad1: f32,
    native_z_origin_y: f32,
    native_z_pan: f32,
};

@group(0) @binding(0) var<uniform> camera: Camera;

@group(1) @binding(0) var atlas: texture_2d<u32>;
@group(1) @binding(1) var atlas_hd: texture_2d<u32>;

@group(2) @binding(0) var palette: texture_2d<f32>;
@group(2) @binding(1) var house_ramp: texture_2d<f32>;
@group(2) @binding(2) var palette_sampler: sampler;

struct Instance {
    @location(0) position: vec2f,
    @location(1) size: vec2f,
    @location(2) uv_origin: vec2f,
    @location(3) uv_size: vec2f,
    @location(5) tint: vec3f,
    @location(6) alpha: f32,
    @location(7) remap_row: u32,
    @location(8) fx_flags: u32,
    @location(9) fx_params: vec4f,
    @location(10) sinking_row: f32,
    @location(11) z_adjust: f32,
    @location(12) z_gradient: u32,
    @location(13) z_rect: vec2f,
    @location(14) palette_light: vec4u,
    @location(15) source_palette: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) atlas_uv: vec2f,
    @location(1) tint: vec3f,
    @location(2) alpha: f32,
    @location(3) @interpolate(flat) remap_row: u32,
    @location(4) @interpolate(flat) fx_flags: u32,
    @location(5) fx_params: vec4f,
    @location(6) @interpolate(flat) sinking_row: f32,
    @location(7) world_pos: vec2f,
    @location(8) @interpolate(flat) rect_top_height: vec2f,
    @location(9) @interpolate(flat) z_adjust: f32,
    @location(10) @interpolate(flat) z_gradient: u32,
    @location(11) @interpolate(flat) palette_light: vec4u,
    @location(12) @interpolate(flat) source_palette: u32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) idx: u32,
    instance: Instance,
) -> VertexOutput {
    var quad_pos = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );
    var quad_uv = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );

    let local: vec2f = quad_pos[idx];
    let pixel_pos: vec2f = world_block_corner(instance.position + local * instance.size
        - camera.camera_pos);

    let clip_x: f32 = (pixel_pos.x / camera.screen_size.x) * 2.0 - 1.0;
    let clip_y: f32 = -((pixel_pos.y / camera.screen_size.y) * 2.0 - 1.0);

    var out: VertexOutput;
    out.clip_position = vec4f(clip_x, clip_y, 0.5, 1.0);
    out.atlas_uv = instance.uv_origin + quad_uv[idx] * instance.uv_size;
    out.tint = instance.tint;
    out.alpha = instance.alpha;
    out.remap_row = instance.remap_row;
    out.fx_flags = instance.fx_flags;
    out.fx_params = instance.fx_params;
    out.sinking_row = instance.sinking_row;
    out.world_pos = instance.position + local * instance.size;
    out.rect_top_height = select(
        vec2f(instance.position.y, instance.size.y),
        instance.z_rect,
        instance.z_rect.y > 0.0,
    );
    out.z_adjust = instance.z_adjust;
    out.z_gradient = instance.z_gradient;
    out.palette_light = instance.palette_light;
    out.source_palette = instance.source_palette;
    return out;
}



fn native_candidate(in: VertexOutput) -> i32 {
    let view_top: f32 = camera.camera_pos.y + camera.native_z_origin_y;
    let candidate: vec2i = unit_composite_candidate(in.rect_top_height, in.world_pos.y,
        in.z_gradient, in.z_adjust,
        view_rows(view_top, in.fx_params.w, camera.screen_size.y / camera.zoom),
        native_z_origin_row(view_top, camera.native_z_pan));
    if (candidate.y == 0) {
        discard;
    }
    return candidate.x;
}

fn voxel_source_rgb(index: u32, remap_row: u32, source_palette: u32) -> vec3f {
    if source_palette == 0u && index >= 16u && index < 32u {
        return textureLoad(house_ramp, vec2i(i32(index - 16u), i32(remap_row)), 0).rgb;
    }
    return textureLoad(palette, vec2i(i32(index), i32(source_palette)), 0).rgb;
}

fn voxel_byte_at(uv: vec2f) -> u32 {
    let atlas_size: vec2f = vec2f(textureDimensions(atlas));
    let byte = textureLoad(atlas, vec2i(uv * atlas_size), 0).r;
    let hd_size = textureDimensions(atlas_hd);
    if byte == 0u || camera.zoom <= 1.0 || hd_size.x <= 1u {
        return byte;
    }
    let hd_coord = vec2i(clamp(uv * vec2f(hd_size), vec2f(0.0), vec2f(hd_size) - 1.0));
    let hd = textureLoad(atlas_hd, hd_coord, 0).r;
    return select(byte, hd, hd != 0u);
}

fn apply_fx(color: vec4f, _flags: u32, params: vec4f) -> vec4f {
    return vec4f(color.rgb, color.a * params.x);
}




fn debug_depth_color(depth: f32) -> vec4f {
    let rows: f32 = world_row_from_native_depth(depth,
        native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan));
    let g: f32 = fract(rows / 128.0);
    return vec4f(g, g, g, 1.0);
}

struct FragOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

fn voxel_byte(in: VertexOutput) -> u32 {
    return voxel_byte_at(in.atlas_uv);
}

@fragment
fn fs_main(in: VertexOutput) -> FragOutput {
    if ((in.fx_flags & 128u) != 0u && in.world_pos.y >= in.sinking_row) {
        discard;
    }
    let byte = voxel_byte(in);
    if (byte == 0u) {
        discard;
    }
    let z = native_candidate(in);
    if (z > 65535) {
        discard;
    }
    return voxel_pixel(in, byte, max(z, 0));
}

@fragment
fn fs_unread(in: VertexOutput) -> FragOutput {
    if ((in.fx_flags & 128u) != 0u && in.world_pos.y >= in.sinking_row) {
        discard;
    }
    let byte = voxel_byte(in);
    if (byte == 0u) {
        discard;
    }
    return voxel_pixel(in, byte, native_candidate(in));
}

fn voxel_pixel(in: VertexOutput, byte: u32, z: i32) -> FragOutput {
    var out: FragOutput;
    out.depth = stored_native_depth(z);

    if ((in.fx_flags & 64u) != 0u) {
        out.color = vec4f(0.0, 0.0, 0.0, 0.782 * in.alpha);
        return out;
    }

    let rgb = voxel_source_rgb(byte, in.remap_row, in.source_palette);

    let color_flags = in.fx_flags & ~128u;
    var color: vec4f = vec4f(resolve_palette(rgb, in.tint, opaque_palette(in.palette_light, in.alpha, color_flags), byte, tactical_a_at(in.clip_position.xy)), in.alpha);
    color = apply_fx(color, in.fx_flags, in.fx_params);
    out.color = color;
    if (camera.pad1 > 0.5) {
        out.color = debug_depth_color(out.depth);
    }
    return out;
}
