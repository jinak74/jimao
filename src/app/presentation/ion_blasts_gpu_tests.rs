use super::*;
use crate::render::batch::BatchRenderer;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, encoded};
use crate::sim::ion_blast_ripple::FRAME_COUNT;
use crate::util::fnv::{FNV1A64_OFFSET_BASIS, fnv1a64_fold_bytes};
use serde_json::Value;

const VIEW: [u32; 2] = [192, 128];
const SIZE: [u32; 2] = [192, 144];

const RIPPLE_BYTES: [u8; 8] = [0xff, 0x00, 4, 15, 34, 61, 96, 0x8b];

fn background(x: u32, y: u32) -> u16 {
    (x * 0x0123 + y * 0x0b57 + 0x1f) as u16
}

fn ripple_frames() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME_COUNT * 512 * 256);
    for n in 0..FRAME_COUNT {
        for sy in 0..256 {
            for sx in 0..512 {
                bytes.push(RIPPLE_BYTES[(sx * 3 + sy * 5 + n * 7) % RIPPLE_BYTES.len()]);
            }
        }
    }
    bytes
}

fn word(pixel: &[u8], format: wgpu::TextureFormat) -> u16 {
    let (r, b) = if format == wgpu::TextureFormat::Bgra8UnormSrgb {
        (pixel[2], pixel[0])
    } else {
        (pixel[0], pixel[2])
    };
    (u16::from(r >> 3) << 11) | (u16::from(pixel[1] >> 2) << 5) | u16::from(b >> 3)
}

fn seed_depth(
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    depth: &wgpu::TextureView,
    z_origin: i32,
) {
    let shader = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("IonBlast Z fixture"),
            source: wgpu::ShaderSource::Wgsl(
                crate::render::tactical_shader::source(&format!(
                    "@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {{ \
                 let p=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.)); \
                 return vec4f(p[i],0.,1.); }} \
                 @fragment fn fs(@builtin(position) p:vec4f)->@builtin(frag_depth) f32 {{ \
                 let x=i32(p.x); let y=i32(p.y); \
                 return stored_native_depth({z_origin} - y + (x*7 + y*3) % 5 - 2); }}"
                ))
                .into(),
            ),
        });
    let pipeline = gpu
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("IonBlast Z fixture"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("IonBlast Z fixture"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(&pipeline);
    pass.draw(0..3, 0..1);
}

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}
