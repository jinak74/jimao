struct PackedSource { @location(0) word: u32, @location(1) candidate: f32 };
@fragment
fn fs_packed(input: VertexOutput) -> PackedSource {
    if ((input.fx_flags & 128u) != 0u && input.world_pos.y >= input.sinking_row) { discard; }
    let index = voxel_byte_at(input.atlas_uv);
    if index == 0u { discard; }
    let rgb = voxel_source_rgb(index, input.remap_row, input.source_palette);
    var word = native_palette_word(vec3u(round(rgb * 255.0)), index,
        input.palette_light, tactical_a_at(input.clip_position.xy));
    if (u32(input.fx_params.y) & 6u) == 0u {
        word = native_colour_word(word, index, input.palette_light);
    }
    return PackedSource(word | 0x10000u, f32(native_candidate(input)));
}
