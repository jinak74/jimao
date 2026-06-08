use std::path::Path;
use std::time::Duration;

use anyhow::Context;

use crate::app::frontend::fullscreen_movie::SUBTITLE_MARGIN;
use crate::app::movie_subtitles::{BAND_HEIGHT, BAND_WIDTH, Subtitle, movie_subtitles};
use crate::render::batch::{BatchRenderer, DepthAxis};
use crate::render::bit_font::BitFont;
use crate::render::frame_readback::PendingTextureReadback;
use crate::render::gpu::GpuContext;
use crate::render::shell_text::{ScissorRect, ShellTextDraw, draw_clipped};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

const MOVIE_W: i32 = 800;
const MOVIE_H: i32 = 600;

const CROP_Y: u32 = (MOVIE_H as u32) - BAND_HEIGHT as u32;
const CELL_W: u32 = BAND_WIDTH as u32;
const CELL_H: u32 = BAND_HEIGHT as u32;

#[derive(Clone, Copy)]
enum Mode {
    Tight,
    Widened,
    Outlined,
}

const MODES: [Mode; 3] = [Mode::Tight, Mode::Widened, Mode::Outlined];

struct Preview {
    gpu: GpuContext,
    batch: BatchRenderer,
    font: BitFont,
}

impl Preview {
    fn new() -> anyhow::Result<Self> {
        let gpu =
            GpuContext::new_offscreen((MOVIE_W as u32, MOVIE_H as u32), wgpu::Backends::all())?;
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
        let font = BitFont::without_fnt(&gpu.device, &gpu.queue, &batch);
        Ok(Self { gpu, batch, font })
    }

    fn render(
        &self,
        cue: &Subtitle,
        background: [f32; 4],
        mode: Mode,
    ) -> anyhow::Result<(Vec<u8>, ScissorRect)> {
        let margin = match mode {
            Mode::Tight => 0,
            Mode::Widened | Mode::Outlined => SUBTITLE_MARGIN,
        };
        let draws: Vec<ShellTextDraw> = crate::app::frontend::fullscreen_movie::subtitle_draws_ex(
            &self.font,
            cue,
            MOVIE_W,
            MOVIE_H,
            MOVIE_W,
            MOVIE_H,
            matches!(mode, Mode::Outlined),
            margin,
        );
        let device = &self.gpu.device;
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Subtitle Preview Cell"),
            size: wgpu::Extent3d {
                width: MOVIE_W as u32,
                height: MOVIE_H as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: MOVIE_W as u32,
                height: MOVIE_H as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        self.batch.update_camera(
            &self.gpu,
            MOVIE_W as f32,
            MOVIE_H as f32,
            0.0,
            0.0,
            1.0,
            DepthAxis::NONE,
        );
        let buffers: Vec<_> = draws
            .iter()
            .map(|draw| {
                self.batch
                    .create_instance_buffer(&self.gpu, &draw.instances)
            })
            .collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Subtitle Preview"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(background[0]),
                            g: f64::from(background[1]),
                            b: f64::from(background[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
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
            draw_clipped(
                &mut pass,
                &self.batch,
                self.font.atlas(),
                &draws,
                &buffers,
                (MOVIE_W as u32, MOVIE_H as u32),
            );
        }
        let readback = PendingTextureReadback::encode(
            device,
            &mut encoder,
            &color,
            FORMAT,
            MOVIE_W as u32,
            MOVIE_H as u32,
        )?;
        let submission = self.gpu.queue.submit([encoder.finish()]);
        let bgra = readback.finish(device, submission, Duration::from_secs(20))?;

        let band_x = (MOVIE_W - BAND_WIDTH) / 2;
        let mut rgba = Vec::with_capacity((CELL_W * CELL_H * 4) as usize);
        for row in CROP_Y..(CROP_Y + CELL_H) {
            let row_start = (row * MOVIE_W as u32 + band_x as u32) as usize * 4;
            for pixel in bgra[row_start..row_start + CELL_W as usize * 4].chunks_exact(4) {
                rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            }
        }

        let scissor = draws
            .first()
            .map(|draw| ScissorRect {
                x: draw.scissor.x.saturating_sub(band_x as u32),
                y: draw.scissor.y.saturating_sub(CROP_Y),
                w: draw.scissor.w.min(CELL_W),
                h: draw.scissor.h.min(CELL_H),
            })
            .unwrap_or_default();
        Ok((rgba, scissor))
    }
}

fn write_sheet(
    preview: &Preview,
    movie: &str,
    samples: &[&Subtitle],
    out: &Path,
) -> anyhow::Result<()> {
    use image::RgbaImage;

    const BACKGROUNDS: [[f32; 4]; 2] = [[0.05, 0.06, 0.10, 1.0], [0.90, 0.90, 0.86, 1.0]];
    let cell_w = CELL_W as usize;
    let cell_h = CELL_H as usize;
    let cols = MODES.len() * BACKGROUNDS.len();
    let header = 4usize;
    let sheet_w = cell_w * cols;
    let sheet_h = (cell_h + header) * samples.len();
    let mut sheet = vec![0u8; sheet_w * sheet_h * 4];
    for (row, sample) in samples.iter().enumerate() {
        for (col, mode) in MODES.iter().enumerate() {
            for (bi, background) in BACKGROUNDS.iter().enumerate() {
                let (pixels, scissor) = preview.render(sample, *background, *mode)?;
                let cell_col = col * BACKGROUNDS.len() + bi;
                let x0 = cell_col * cell_w;
                let y0 = row * (cell_h + header) + header;
                blit(&mut sheet, sheet_w, x0, y0, cell_w, cell_h, &pixels);
                outline_scissor(&mut sheet, sheet_w, x0, y0, &scissor, [255, 0, 0, 255]);
            }
        }
    }
    let image = RgbaImage::from_raw(sheet_w as u32, sheet_h as u32, sheet)
        .ok_or_else(|| anyhow::anyhow!("sheet buffer size mismatch"))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image.save_with_format(out, image::ImageFormat::Png)?;

    let mut manifest = String::from("row\tmovie\tcolor\ttext\n");
    for (i, cue) in samples.iter().enumerate() {
        let [r, g, b] = cue.rgb();
        manifest.push_str(&format!(
            "{}\t{movie}\t{r}:{g}:{b}\t{}\n",
            i + 1,
            cue.text.as_deref().unwrap_or("")
        ));
    }
    std::fs::write(out.with_extension("tsv"), manifest)?;
    Ok(())
}

fn blit(sheet: &mut [u8], sheet_w: usize, x0: usize, y0: usize, w: usize, h: usize, src: &[u8]) {
    for row in 0..h {
        let dst = ((y0 + row) * sheet_w + x0) * 4;
        let src_row = row * w * 4;
        sheet[dst..dst + w * 4].copy_from_slice(&src[src_row..src_row + w * 4]);
    }
}

fn outline_scissor(
    sheet: &mut [u8],
    sheet_w: usize,
    x0: usize,
    y0: usize,
    rect: &ScissorRect,
    color: [u8; 4],
) {
    let (left, top) = (x0 + rect.x as usize, y0 + rect.y as usize);
    let (right, bottom) = (left + rect.w as usize, top + rect.h as usize);
    for x in left..=right {
        for y in [top, bottom] {
            let at = (y * sheet_w + x) * 4;
            if at + 4 <= sheet.len() {
                sheet[at..at + 4].copy_from_slice(&color);
            }
        }
    }
    for y in top..=bottom {
        for x in [left, right] {
            let at = (y * sheet_w + x) * 4;
            if at + 4 <= sheet.len() {
                sheet[at..at + 4].copy_from_slice(&color);
            }
        }
    }
}

pub fn run(subtitles: &Path, movie: &str, out: &Path) -> anyhow::Result<()> {
    let file = std::fs::read(subtitles).with_context(|| format!("read {}", subtitles.display()))?;
    anyhow::ensure!(
        file.starts_with(&[0xff, 0xfe]) && file.len() % 2 == 0,
        "{} needs UTF-16LE encoding with a byte-order mark",
        subtitles.display()
    );
    let cues = movie_subtitles(&file, movie).unwrap_or_default();
    let visible: Vec<_> = cues
        .iter()
        .filter(|cue| cue.text.as_deref().is_some_and(|text| !text.is_empty()))
        .collect();
    let step = (visible.len() / 4).max(1);
    let samples: Vec<_> = visible.into_iter().step_by(step).take(4).collect();
    anyhow::ensure!(
        !samples.is_empty(),
        "no visible subtitles for {movie:?} in {}",
        subtitles.display()
    );
    eprintln!(
        "Rendering {} subtitle samples x {} modes x 2 backgrounds to {}",
        samples.len(),
        MODES.len(),
        out.display()
    );
    write_sheet(&Preview::new()?, movie, &samples, out)
}
