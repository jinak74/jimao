
struct Draw {
    clip: mat4x4<f32>,
    to_camera: mat4x4<f32>,
    normal0: vec4<f32>,
    normal1: vec4<f32>,
    normal2: vec4<f32>,
    base_color: vec4<f32>,
    emissive: vec4<f32>,
    light: vec4<f32>,
    flags: vec4<u32>,
    ramp: array<vec4<f32>, 16>,
    view: vec4<f32>,
    pages: array<vec4<f32>, 8>,
}

@group(0) @binding(0) var<uniform> draw: Draw;
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(1) var emissive_texture: texture_2d<f32>;
@group(1) @binding(2) var mask_texture: texture_2d<f32>;
@group(1) @binding(3) var model_sampler: sampler;
@group(1) @binding(4) var normal_texture: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) camera: vec3<f32>,
}

@vertex
fn vs_main(vertex: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = draw.clip * vec4<f32>(vertex.position, 1.0);
    let normal = mat3x3<f32>(draw.normal0.xyz, draw.normal1.xyz, draw.normal2.xyz);
    out.normal = normal * vertex.normal;
    out.uv = vertex.uv;
    out.color = vertex.color;
    out.camera = (draw.to_camera * vec4<f32>(vertex.position, 1.0)).xyz;
    return out;
}

struct FragmentOut {
    @location(0) color: vec4<f32>,
    @location(1) index: u32,
}

fn bent_normal(n: vec3<f32>, t: vec3<f32>, dp1: vec3<f32>, dp2: vec3<f32>, duv1: vec2<f32>, duv2: vec2<f32>) -> vec3<f32> {
    let dp2_perp = cross(dp2, n);
    let dp1_perp = cross(n, dp1);
    let tangent = dp2_perp * duv1.x + dp1_perp * duv2.x;
    let bitangent = dp2_perp * duv1.y + dp1_perp * duv2.y;
    let size = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if size <= 0.0 {
        return n;
    }
    let scale = inverseSqrt(size);
    let bent = mat3x3<f32>(tangent * scale, bitangent * scale, n) * vec3<f32>(t.x, -t.y, t.z);
    let length_bent = length(bent);
    return select(n, bent / length_bent, length_bent > 1e-6);
}

fn srgb_byte(linear: f32) -> f32 {
    let c = clamp(linear, 0.0, 1.0);
    let encoded = select(1.055 * pow(c, 1.0 / 2.4) - 0.055, c * 12.92, c <= 0.0031308);
    return encoded * 255.0;
}

fn srgb_encode(linear: vec3<f32>) -> vec3<f32> {
    let c = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn srgb_decode(encoded: vec3<f32>) -> vec3<f32> {
    let c = clamp(encoded, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn vpl_page(page: u32) -> f32 {
    return draw.pages[page / 4u][page % 4u];
}

@fragment
fn fs_main(in: VertexOut) -> FragmentOut {
    let dp1 = dpdx(in.camera);
    let dp2 = dpdy(in.camera);
    let duv1 = dpdx(in.uv);
    let duv2 = dpdy(in.uv);
    let normal_sample = textureSample(normal_texture, model_sampler, in.uv).xyz * 2.0 - vec3<f32>(1.0);
    let base = draw.base_color * in.color * textureSample(base_texture, model_sampler, in.uv);
    let mask = textureSample(mask_texture, model_sampler, in.uv);
    let emissive = textureSample(emissive_texture, model_sampler, in.uv).rgb * draw.emissive.rgb;
    let cutoff = select(0.5, draw.light.w, draw.flags.z == 1u);
    if draw.flags.z != 0u && base.a < cutoff {
        discard;
    }
    var color = base.rgb;
    var lit = true;
    if mask.r >= 0.5 {
        if draw.flags.w != 0u {
            let brightness = srgb_byte(max(max(color.r, color.g), color.b));
            let step = min(u32((255.0 - brightness) / 17.0), 15u);
            color = draw.ramp[step].rgb;
        }
    } else if mask.g >= 0.5 {
        lit = false;
    }
    if max(max(emissive.r, emissive.g), emissive.b) >= 0.5 {
        color = emissive;
        lit = false;
    }
    var out: FragmentOut;
    if lit {
        let size = max(length(in.normal), 1e-6);
        var n = in.normal / size;
        if draw.flags.x != 0u {
            n = bent_normal(n, normal_sample, dp1, dp2, duv1, duv2);
        }
        let l = draw.light.xyz;
        let diffuse = max(dot(n, l), 0.0);
        let half_vector = normalize(l + draw.view.xyz);
        let h = dot(half_vector, n);
        let specular = select(max(h / (3.0 - 2.0 * h), 0.0), 0.0, draw.flags.y != 0u);
        let page = clamp((diffuse + specular) * 16.0, 0.0, 31.0);
        let low = u32(floor(page));
        let brightness = mix(vpl_page(low), vpl_page(min(low + 1u, 31u)), page - f32(low));
        color = srgb_decode(srgb_encode(color) * brightness);
        out.index = 1u;
    } else {
        out.index = 240u;
    }
    out.color = vec4<f32>(color, 1.0);
    return out;
}
