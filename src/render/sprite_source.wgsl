@group(1) @binding(0) var t_sprite: texture_2d<f32>;
@group(1) @binding(1) var s_sprite: sampler;
@group(1) @binding(3) var source_indices: texture_2d<u32>;
@group(1) @binding(4) var source_house: texture_2d<f32>;
@group(1) @binding(5) var source_ramps: texture_2d<f32>;

fn source_hd() -> bool {
    return textureDimensions(source_ramps).x > 1u;
}

fn source_shp_hd() -> bool {
    return textureDimensions(source_ramps).x <= 1u && textureDimensions(source_house).x > 1u;
}

fn shp_hd_color(twin: vec4f, index: u32, source_palette: u32) -> vec4f {
    if twin.a < 0.5 || index == 0u {
        return vec4f(0.0);
    }
    let own = indexed_color(index, source_palette);
    let stored = twin.rgb / twin.a;
    var rgb: vec3f;
    if index >= 16u && index < 32u {
        rgb = own.rgb * (stored.r * 2.5);
    } else {
        rgb = own.rgb + (stored - 128.0 / 255.0) * 2.0;
    }
    return vec4f(clamp(rgb, vec3f(0.0), vec3f(1.0)), own.a);
}

fn twin_lod(size: vec2u, uv_dx: vec2f, uv_dy: vec2f) -> f32 {
    let dims = vec2f(size);
    let span = max(length(uv_dx * dims), length(uv_dy * dims));
    return max(log2(max(span, 1e-6)), 0.0);
}

fn hd_source_color(premultiplied: vec4f, house: vec4f, index: u32, source_palette: u32) -> vec4f {
    if premultiplied.a < 0.5 || index == 0u {
        return vec4f(0.0);
    }
    var colour = premultiplied.rgb;
    if picture_house(source_palette) && house.g > 0.0 {
        let step = u32(round(house.r / house.g * 15.0));
        let ramp = textureLoad(source_ramps, picture_ramp_texel(source_palette, step), 0).rgb;
        colour = colour + srgb_encode(ramp) * house.g;
    }
    return vec4f(min(colour / premultiplied.a, vec3f(1.0)), 1.0);
}

fn source_texel(uv: vec2f) -> vec2i {
    let dims = vec2f(textureDimensions(source_indices));
    return vec2i(clamp(uv * dims, vec2f(0.0), dims - 1.0));
}

fn indexed_color(index: u32, source_palette: u32) -> vec4f {
    let color = textureLoad(t_sprite, vec2i(i32(index), i32(source_palette) - 1), 0);
    return vec4f(color.rgb, select(color.a, 0.0, index == 0u));
}

fn source_color(texel: vec2i, index: u32, source_palette: u32) -> vec4f {
    let planes = vec2i(textureDimensions(source_indices));
    var twin = vec2i(textureDimensions(t_sprite));
    if source_shp_hd() {
        twin = vec2i(textureDimensions(source_house));
    }
    return loaded_source_color(texel, texel * twin / planes, index, source_palette);
}

fn source_color_at(uv: vec2f, index: u32, source_palette: u32) -> vec4f {
    var twin = vec2f(textureDimensions(t_sprite));
    if source_shp_hd() {
        twin = vec2f(textureDimensions(source_house));
    }
    let twin_texel = vec2i(clamp(uv * twin, vec2f(0.0), twin - 1.0));
    return loaded_source_color(source_texel(uv), twin_texel, index, source_palette);
}

fn loaded_source_color(texel: vec2i, twin_texel: vec2i, index: u32, source_palette: u32) -> vec4f {
    if source_palette != 0u && !picture_house(source_palette) {
        if source_shp_hd() {
            return shp_hd_color(textureLoad(source_house, twin_texel, 0), index, source_palette);
        }
        return indexed_color(index, source_palette);
    }
    if source_hd() {
        let house_texel = min(twin_texel, vec2i(textureDimensions(source_house)) - 1);
        return hd_source_color(
            textureLoad(t_sprite, twin_texel, 0),
            textureLoad(source_house, house_texel, 0),
            index,
            source_palette,
        );
    }
    return rgba_source_color(textureLoad(t_sprite, texel, 0));
}

fn rgba_source_color(color: vec4f) -> vec4f {
    return vec4f(srgb_encode(color.rgb), color.a);
}

fn sampled_source_color(uv: vec2f, index: u32, source_palette: u32) -> vec4f {
    let uv_dx = dpdx(uv);
    let uv_dy = dpdy(uv);
    if source_palette != 0u && !picture_house(source_palette) {
        if source_shp_hd() {
            let lod = twin_lod(textureDimensions(source_house), uv_dx, uv_dy);
            return shp_hd_color(textureSampleLevel(source_house, s_sprite, uv, lod), index, source_palette);
        }
        return indexed_color(index, source_palette);
    }
    if source_hd() {
        let lod = twin_lod(textureDimensions(t_sprite), uv_dx, uv_dy);
        return hd_source_color(
            textureSampleLevel(t_sprite, s_sprite, uv, lod),
            textureSampleLevel(source_house, s_sprite, uv, lod),
            index,
            source_palette,
        );
    }
    return rgba_source_color(textureSampleLevel(t_sprite, s_sprite, uv, 0.0));
}
