fn native_half_word(word: u32) -> u32 {
    return (word >> 1u) & 0x7befu;
}

fn native_rgb565_word(rgb: vec3u) -> u32 {
    return ((rgb.r >> 3u) << 11u) | ((rgb.g >> 2u) << 5u) | (rgb.b >> 3u);
}
