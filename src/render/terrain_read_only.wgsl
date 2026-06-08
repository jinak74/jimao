@group(3) @binding(0) var read_only_bodies: texture_2d<u32>;

@fragment
fn fs_read_only_body(input: VertexOutput) -> @location(0) u32 {
    let admitted = admitted_pixel(input);
    return (input.command_ordinal << 16u) | body_word(body_color(input, admitted.index));
}

@fragment
fn fs_read_only_shadow(input: VertexOutput) -> @location(0) vec4f {
    let admitted = admitted_pixel(input);
    let last_body = textureLoad(read_only_bodies, vec2i(input.position.xy), 0).r >> 16u;
    if input.command_ordinal <= last_body { discard; }
    return vec4f(1.0 / 255.0);
}
