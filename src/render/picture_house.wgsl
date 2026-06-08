const PICTURE_HOUSE: u32 = 0x80000000u;

fn picture_house(source_palette: u32) -> bool {
    return (source_palette & PICTURE_HOUSE) != 0u;
}

fn picture_ramp_texel(source_palette: u32, step: u32) -> vec2i {
    let house = source_palette & 0xFFu;
    return vec2i(i32((house % 16u) * 16u + min(step, 15u)), i32(house / 16u));
}
