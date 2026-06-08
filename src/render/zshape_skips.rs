use std::collections::HashMap;

use crate::render::batch::BatchRenderer;
use crate::render::native_z::zshape_skip_overshoot;
use crate::render::sprite_atlas::{ShpSpriteEntry, ShpSpriteKey, SpriteAtlas};

pub(crate) const SKIP_TABLE_ROWS: u32 = 1024;

pub(crate) const SKIP_TABLE_SLOTS: u32 = 32;

#[derive(Default)]
pub(crate) struct ZShapeSkips {

    decoded: HashMap<ShpSpriteKey, Option<Vec<u8>>>,

    rows: Vec<u8>,
}

impl ZShapeSkips {

    pub(crate) fn slot(
        &mut self,
        atlas: &SpriteAtlas,
        key: &ShpSpriteKey,
        entry: &ShpSpriteEntry,
        skip: f32,
    ) -> f32 {
        let skip = skip as usize;
        let [width, height] = entry.pixel_size.map(|pixels| pixels as usize);
        if skip == 0 || skip >= width {
            return 0.0;
        }
        let Self { decoded, rows } = self;
        let Some(indices) = decoded.entry(key.clone()).or_insert_with(|| {
            atlas
                .frame_indices(key)
                .filter(|indices| indices.len() == width * height)
        }) else {
            return 0.0;
        };
        let per_slot = SKIP_TABLE_ROWS as usize;
        if rows.len() / per_slot >= SKIP_TABLE_SLOTS as usize {
            return 0.0;
        }
        let mut slot = [0u8; SKIP_TABLE_ROWS as usize];
        for (overshoot, row) in slot.iter_mut().zip(indices.chunks_exact(width)) {
            *overshoot = zshape_skip_overshoot(row, skip);
        }
        if slot.iter().all(|&overshoot| overshoot == 0) {
            return 0.0;
        }
        rows.extend_from_slice(&slot);
        (rows.len() / per_slot) as f32
    }

    pub(crate) fn upload(&mut self, batch: &BatchRenderer, queue: &wgpu::Queue) {
        batch.write_zshape_skips(queue, &self.rows);
        self.rows.clear();
    }

    pub(crate) fn forget_frames(&mut self) {
        self.decoded.clear();
    }
}
