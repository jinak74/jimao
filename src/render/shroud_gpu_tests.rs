use super::{
    batch::{BatchRenderer, DepthAxis, SpriteInstance},
    native_z,
    palette_light::PaletteLight,
    shroud_buffer::ShroudBuffer,
    tactical_draw_plan::RenderZPolicy,
    terrain_draw::{DestinationEditCommand, TerrainDrawRenderer, TerrainPiece},
    terrain_draw_gpu_tests::{Gpu, camera, clear, encoded},
};
use serde_json::Value;
use wgpu::util::DeviceExt;

fn buffer(gpu: &Gpu, instances: &[SpriteInstance]) -> wgpu::Buffer {
    gpu.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Native A composition inputs"),
            contents: bytemuck::cast_slice(instances),
            usage: wgpu::BufferUsages::VERTEX,
        })
}
fn light(row: &Value) -> PaletteLight {
    let brightness = row["brightness"].as_i64().unwrap() as i32;
    match row["profile"].as_str().unwrap() {
        "plain1" => PaletteLight::plain(1, brightness),
        "plain53" => PaletteLight::plain(53, brightness),
        "light27" => PaletteLight::new([1000; 3], 27, brightness, false),
        "scheme53" => PaletteLight::color_scheme([1000; 3], brightness),
        name => panic!("unrecognized native profile {name}"),
    }
}
fn load_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Raw surface then native A blit"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

#[test]
#[ignore = "requires GPU; one camera draws the world and the frame UI at the window's pixels"]
fn match_camera_draws_world_and_frame_ui_at_the_window_pixels() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;

    let size = [12, 8];
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.update_match_camera(
        &gpu.queue,
        size.map(|v| v as f32),
        [0.0; 2],
        2.0,
        2.0,
        DepthAxis::NONE,
    );
    assert_eq!(batch.camera_uniform().zoom, 2.0);
    assert_eq!(batch.ui_camera_uniform().zoom, 2.0);
    assert_eq!(batch.ui_camera_uniform().screen_size, [12.0, 8.0]);
    let red =
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &[255, 0, 0, 255], 1, 1, None);
    let green =
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &[0, 255, 0, 255], 1, 1, None);
    let world = buffer(
        &gpu,
        &[SpriteInstance {
            size: [6.0, 4.0],
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        }],
    );

    let ui = buffer(
        &gpu,
        &[SpriteInstance {
            position: [4.0, 0.0],
            size: [2.0, 4.0],
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        }],
    );

    let clip = crate::app::renderer_state::scale_frame_rect(2.0, (12, 8), (0, 1, 4, 3));
    assert_eq!(clip, [0, 2, 8, 6]);
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &cv,
        &dv,
        65535,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = load_pass(&mut encoder, &cv, &dv);
        pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
        batch.draw_passthrough_range(&mut pass, &red, &world, 0, 1);
        pass.set_scissor_rect(0, 0, size[0], size[1]);
        batch.draw_with_buffer_ui_passthrough(&mut pass, &green, &ui, 1);
    }
    let reads = [gpu.read(&mut encoder, &color)];
    let output = gpu.finish(encoder, &reads, size);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let expected = if x >= 8 {
                [0, 255, 0, 255]
            } else if y >= 2 {
                [0, 0, 255, 255]
            } else {
                [0, 0, 0, 255]
            };
            let offset = ((y * size[0] + x) * 4) as usize;
            assert_eq!(
                &output[0][offset..offset + 4],
                &expected,
                "composition pixel {x},{y}"
            );
        }
    }
}
