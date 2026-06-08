struct DepthTestedOutput {
    @location(0) color: vec4f,
    @location(1) shadows: vec4f,
    @builtin(frag_depth) depth: f32,
};

fn depth_tested(input: VertexOutput, shadow: bool, wrapped: bool) -> DepthTestedOutput {
    let pixel = own_pixel(input);
    if pixel.candidate > 65535 || (pixel.candidate < 0) != wrapped { discard; }
    var output: DepthTestedOutput;
    output.depth = stored_native_depth(pixel.candidate);
    if shadow {
        output.shadows = vec4f(1.0 / 255.0);
    } else {
        output.color = vec4f(body_color(input, pixel.index), 1.0);
    }
    return output;
}
@fragment
fn fs_depth_body(input: VertexOutput) -> DepthTestedOutput { return depth_tested(input, false, false); }
@fragment
fn fs_depth_shadow(input: VertexOutput) -> DepthTestedOutput { return depth_tested(input, true, false); }
@fragment
fn fs_depth_body_wrapped(input: VertexOutput) -> DepthTestedOutput { return depth_tested(input, false, true); }
@fragment
fn fs_depth_shadow_wrapped(input: VertexOutput) -> DepthTestedOutput { return depth_tested(input, true, true); }

fn packed_body(input: VertexOutput, body: DepthTestedOutput) -> DepthTestedOutput {
    var output = body;
    if input.palette_light.x >> 24u == 0u {
        output.color = vec4f(retail_linear(body_word(output.color.rgb)), 1.0);
    }
    return output;
}
@fragment
fn fs_depth_read_only_body(input: VertexOutput) -> DepthTestedOutput {
    return packed_body(input, depth_tested(input, false, false));
}
@fragment
fn fs_depth_read_only_body_wrapped(input: VertexOutput) -> DepthTestedOutput {
    return packed_body(input, depth_tested(input, false, true));
}
