use std::collections::BTreeMap;

use crate::render::draw_state::{DrawState, FX_SINKING_CLIP};

#[derive(Debug, Default)]
pub(crate) struct SinkingWaterlines {
    rows: BTreeMap<u64, i16>,
}

impl SinkingWaterlines {

    pub(crate) fn unit_draw(&mut self, id: u64, sinking: bool, world_bottom: i32) -> Option<i16> {
        if let Some(row) = self.retained_clip(id) {
            return Some(row);
        }
        if sinking {
            self.rows.insert(id, world_bottom as i16);
        }
        None
    }

    pub(crate) fn retained_clip(&self, id: u64) -> Option<i16> {
        self.rows.get(&id).copied().filter(|&row| row > 0)
    }

    pub(crate) fn saved(&self) -> Vec<(u64, i16)> {
        self.rows.iter().map(|(&id, &row)| (id, row)).collect()
    }

    pub(crate) fn restore(&mut self, rows: impl IntoIterator<Item = (u64, i16)>) {
        self.rows = rows.into_iter().collect();
    }

    pub(crate) fn clear(&mut self) {
        self.rows.clear();
    }

    pub(crate) fn retain(&mut self, mut live: impl FnMut(u64) -> bool) {
        self.rows.retain(|&id, _| live(id));
    }
}

pub(crate) fn apply_waterline_clip(draw: &mut DrawState, row: Option<i16>) {
    draw.fx_flags &= !FX_SINKING_CLIP;
    if let Some(row) = row {
        draw.fx_flags |= FX_SINKING_CLIP;
        draw.sinking_row = f32::from(row);
    }
}

#[cfg(all(test, any(tests_render_s_z, tests_app_presentation_render)))]
pub(crate) mod tests {
    use super::*;
    use serde_json::Value;

    pub(crate) fn draw_input(cache: &mut SinkingWaterlines, input: &Value) -> Option<i16> {
        let n = |name: &str| input[name].as_i64().unwrap() as i32;
        cache.unit_draw(
            1,
            n("sinking") != 0,
            n("camera_world_y")
                .wrapping_add(n("draw_y"))
                .wrapping_add(n("raster_y"))
                .wrapping_sub(128)
                .wrapping_add(n("raster_height")),
        )
    }

}
