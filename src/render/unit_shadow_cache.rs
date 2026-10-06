use super::{UnitAtlas, UnitSpriteEntry, UnitSpriteKey};

pub(crate) struct UnitShadowPart {
    pub entry: UnitSpriteEntry,
    pub point: [i32; 2],
    pub posed: bool,
}

impl UnitAtlas {

    #[cfg(test)]
    pub(crate) fn prepare_native_shadow(
        &self,
        key: &UnitSpriteKey,
        flushes: u32,
        parts: impl IntoIterator<Item = (UnitSpriteEntry, [f32; 2])>,
    ) -> bool {
        self.prepare_native_shadow_with(key, flushes, |body| {
            let mut any = false;
            for (part, offset) in parts {
                any = true;
                let point = [
                    128 + part.offset_x as i32 + offset[0] as i32,
                    128 + part.offset_y as i32 + offset[1] as i32,
                ];
                if !self.stamp_shadow_part(body, &part, point) {
                    return false;
                }
            }
            any
        })
    }

    pub(crate) fn prepare_native_shadow_with(
        &self,
        key: &UnitSpriteKey,
        flushes: u32,
        stamp: impl FnOnce(&mut [u8]) -> bool,
    ) -> bool {
        if self
            .shadow_masks
            .borrow()
            .get(key)
            .is_some_and(|(filled, _)| *filled == flushes)
        {
            return true;
        }
        let Some(sprite) = self.masked_shadow(key, [0, 0], stamp) else {
            return false;
        };
        let Some(entry) = self.get(key) else {
            return false;
        };

        self.resident
            .borrow_mut()
            .restage(&entry, sprite.palette_indices.clone());
        self.shadow_masks
            .borrow_mut()
            .insert(key.clone(), (flushes, sprite.palette_indices));
        true
    }

    pub(crate) fn shadow_pool_bytes(&self, key: &UnitSpriteKey) -> Option<u32> {
        let masks = self.shadow_masks.borrow();
        let Some((_, mask)) = masks.get(key) else {
            return self.pool_bytes(key);
        };
        let entry = self.get(key)?;
        Some(crate::render::voxel_image_cache::sprite_pool_bytes(
            mask,
            entry.pixel_size.map(|side| side as u32),
            [entry.offset_x, entry.offset_y],
            None,
        ))
    }

    pub(crate) fn stamp_shadow_part(
        &self,
        body: &mut [u8],
        part: &UnitSpriteEntry,
        point: [i32; 2],
    ) -> bool {
        let resident = self.resident.borrow();
        let Some(source) = resident.rendered_by_place(part) else {
            return false;
        };
        composite_mask_part(body, &source.pixels, source.width, source.height, point);
        true
    }

    pub(crate) fn masked_shadow(
        &self,
        key: &UnitSpriteKey,
        body_offset: [i32; 2],
        stamp: impl FnOnce(&mut [u8]) -> bool,
    ) -> Option<super::vxl_raster::VxlSprite> {
        self.get(key).filter(|e| e.native_draw_bounds.is_some())?;

        let (mut pixels, width, height, offset, center) = {
            let resident = self.resident.borrow();
            let template = resident.rendered_by_key(key)?;
            (
                template.pixels.clone(),
                template.width,
                template.height,
                [template.offset_x, template.offset_y],
                template.shadow_center,
            )
        };
        with_shadow_body(|body| {
            if !stamp(body) {
                return None;
            }
            let sample_offset = if body_offset == [0, 0] {
                [0, 0]
            } else {
                super::vxl_raster::shadow::body_sample_offset(center?, body_offset)?
            };
            super::vxl_raster::shadow::mask_body(
                &mut pixels,
                width,
                offset.map(|v| v as i32),
                body,
                sample_offset,
            )
        })?;
        Some(super::vxl_raster::VxlSprite {
            palette_indices: pixels,
            depth: Vec::new(),
            width,
            height,
            offset_x: offset[0],
            offset_y: offset[1],
            hd: None,
        })
    }
}

fn with_shadow_body<R>(body: impl FnOnce(&mut [u8]) -> R) -> R {
    thread_local! {
        static BODY: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(Vec::new());
    }
    BODY.with(|plane| {
        let mut plane = plane.borrow_mut();
        if plane.len() != 65536 {
            plane.resize(65536, 0);
        }
        plane.fill(0);
        body(plane.as_mut_slice())
    })
}

pub(crate) fn composite_mask_part(
    body: &mut [u8],
    source: &[u8],
    width: u32,
    height: u32,
    point: [i32; 2],
) {
    for y in 0..height {
        let dy = point[1] + y as i32;
        if !(0..256).contains(&dy) {
            continue;
        }
        for x in 0..width {
            let dx = point[0] + x as i32;
            if !(0..256).contains(&dx) {
                continue;
            }
            if source[(y * width + x) as usize] != 0 {
                body[(dy * 256 + dx) as usize] = 1;
            }
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
#[path = "unit_shadow_tests.rs"]
mod tests;
