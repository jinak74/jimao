@group(2) @binding(0) var old_words: texture_2d<u32>;
@group(2) @binding(1) var old_depth: texture_2d<f32>;

struct TerrainOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

struct AdmittedPixel { index: u32, candidate: i32 };

fn edit_z(world_y: f32, top_height: vec2f, z_adjust: f32, z_gradient: u32, view_height: f32) -> i32 {
    let top = i32(round(top_height.x));
    let seed = shp_seed_rows(vec2i(top, top + max(i32(round(top_height.y)), 1)), z_gradient,
        tactical_view_rows(view_height));
    let height = max(seed.y - seed.x, 1);
    let row = clamp(i32(floor(world_y)) - seed.x, 0, height - 1);
    return native_row_z(z_gradient & 0xFFu,
        seed.x - native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan),
        height, i32(round(z_adjust)), row);
}

fn own_pixel(input: VertexOutput) -> AdmittedPixel {
    let index = textureLoad(source_indices, source_texel(input.uv), 0).r;
    if index == 0u { discard; }
    return AdmittedPixel(index, edit_z(input.world_pos.y, input.rect.yw, input.z_adjust,
        input.z_gradient, input.fx_params.w));
}

fn snapshot_z(input: VertexOutput) -> i32 {
    return decoded_native_z(textureLoad(old_depth, vec2i(input.position.xy), 0).r);
}

fn admit(own: AdmittedPixel, previous: i32) -> AdmittedPixel {
    if own.candidate >= previous { discard; }
    return own;
}

fn admitted_pixel(input: VertexOutput) -> AdmittedPixel {
    return admit(own_pixel(input), snapshot_z(input));
}

fn body_color(input: VertexOutput, index: u32) -> vec3f {
    let color = source_color(source_texel(input.uv), index, input.source_palette);
    return resolve_palette(color.rgb, input.tint, input.palette_light, index, tactical_a_at(input.position.xy));
}

fn body_word(color: vec3f) -> u32 {
    return native_rgb565_word(vec3u(round(clamp(srgb_encode(color), vec3f(0.0), vec3f(1.0)) * 255.0)));
}

struct EditRecord {
    quad: vec4f,
    uv: vec4f,
    rect: vec4u,
    light: vec4u,
    params: vec4u,
    earlier: vec2u,
    view_height: f32,
};
@group(3) @binding(1) var<uniform> edits: array<EditRecord, 64>;

struct ReplayedPixel { index: u32, texel: vec2i, candidate: i32 };

fn replayed_pixel(edit: EditRecord, position: vec2f) -> ReplayedPixel {
    var none: ReplayedPixel;
    let p = vec2u(position);
    if any(p < edit.rect.xy) || any(p >= edit.rect.xy + edit.rect.zw) { return none; }
    let local = position - (edit.quad.xy - camera.camera_pos);
    if any(local < vec2f(0.0)) || any(local >= edit.quad.zw) { return none; }
    let t = local / edit.quad.zw;
    let texel = source_texel(edit.uv.xy + t * edit.uv.zw);
    let world_y = edit.quad.y + t.y * edit.quad.w;
    return ReplayedPixel(textureLoad(source_indices, texel, 0).r, texel,
        edit_z(world_y, edit.quad.yw, bitcast<f32>(edit.params.x), edit.params.y, edit.view_height));
}

struct Replayed { z: i32, body: u32, halves: u32 };
fn replay_earlier(input: VertexOutput) -> Replayed {
    var state = Replayed(snapshot_z(input), 0u, 0u);
    let slot = input.command_ordinal - 1u;
    let earlier = edits[slot].earlier;
    for (var j = 0u; j < slot; j++) {
        if ((select(earlier.x, earlier.y, j >= 32u) >> (j % 32u)) & 1u) == 0u { continue; }
        let edit = edits[j];
        let pixel = replayed_pixel(edit, input.position.xy);
        if pixel.index == 0u || pixel.candidate >= state.z { continue; }
        state.z = i32(bitcast<u32>(pixel.candidate) & 65535u);
        if edit.params.w == 0u {
            state.body = j + 1u;
            state.halves = 0u;
        } else {
            state.halves += 1u;
        }
    }
    return state;
}

fn terrain_pixel(input: VertexOutput, shadow: bool) -> TerrainOutput {
    let own = own_pixel(input);
    let state = replay_earlier(input);
    let admitted = admit(own, state.z);
    var output: TerrainOutput;
    output.depth = stored_native_depth(admitted.candidate);
    if shadow {
        var word = textureLoad(old_words, vec2i(input.position.xy), 0).r;
        if state.body != 0u {
            let edit = edits[state.body - 1u];
            let pixel = replayed_pixel(edit, input.position.xy);
            let color = source_color(pixel.texel, pixel.index, edit.params.z);
            word = native_light_word(color.rgb, edit.light, pixel.index,
                tactical_a_at(input.position.xy));
        }
        for (var i = 0u; i <= state.halves; i++) { word = native_half_word(word); }
        output.color = vec4f(retail_linear(word), 1.0);
    } else {
        output.color = vec4f(body_color(input, admitted.index), 1.0);
    }
    return output;
}
@fragment
fn fs_body(input: VertexOutput) -> TerrainOutput { return terrain_pixel(input, false); }
@fragment
fn fs_shadow(input: VertexOutput) -> TerrainOutput { return terrain_pixel(input, true); }
