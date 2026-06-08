use crate::render::batch::{BatchRenderer, BatchTexture};

use super::compose::{PICTURE_FORMAT, SurfaceTextures};
use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::{MINIMAP_HEIGHT, MINIMAP_WIDTH};

pub(super) struct HdRadar {
    scale: u32,

    picture: BatchTexture,
    textures: SurfaceTextures,

    revision: u64,

    origin: [i32; 2],
    size: [i32; 2],
}

impl HdRadar {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        native: NativeRadarSurfaceGeometry,
        scale: u32,
        shroud_cells: &[[u32; 2]],
        (words, revision): (&[u16], u64),
    ) -> Self {
        let geometry = native.subdivided(scale);
        let offset = native.aperture_offset();
        let scaled = scale as i32;
        let (width, height) = geometry.generated_size();
        Self {
            scale,
            picture: batch.create_render_target_texture(
                device,
                MINIMAP_WIDTH * scale,
                MINIMAP_HEIGHT * scale,
                PICTURE_FORMAT,
            ),
            textures: SurfaceTextures::new(device, queue, (width, height), shroud_cells, words),
            revision,
            origin: [offset.0.max(0) * scaled, offset.1.max(0) * scaled],
            size: [width, height],
        }
    }

    pub const fn scale(&self) -> u32 {
        self.scale
    }

    pub const fn origin(&self) -> [i32; 2] {
        self.origin
    }

    pub const fn size(&self) -> [i32; 2] {
        self.size
    }

    pub fn picture(&self) -> &BatchTexture {
        &self.picture
    }

    pub(super) fn textures(&self) -> &SurfaceTextures {
        &self.textures
    }

    pub fn refresh(&mut self, queue: &wgpu::Queue, (words, revision): (&[u16], u64)) -> bool {
        let changed = revision != self.revision;
        if changed {
            self.textures.write_words(queue, words);
            self.revision = revision;
        }
        changed
    }
}
