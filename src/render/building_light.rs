use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};
pub const TYPE16_MASK_WIDTH: usize = 256;
pub const TYPE16_MASK_HEIGHT: usize = 128;
pub const TYPE16_MASK_COUNT: usize = 10;
const PEAKS: [u8; 10] = [128, 122, 116, 110, 104, 98, 92, 86, 80, 74];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Type16MaskDescriptor {
    pub mask_index: u8,
    pub peak: u8,
}
pub fn type16_mask_descriptor(stage: u8) -> Option<Type16MaskDescriptor> {
    let i = stage.checked_sub(80)?;
    let peak = *PEAKS.get(usize::from(i))?;
    Some(Type16MaskDescriptor {
        mask_index: 64 + i,
        peak,
    })
}

pub fn type16_circle_radius(radius: i32) -> i32 {
    let scale = X::load_f64(NativeF64Bits::from_bits(0xbf66db6db6db6db7)).unwrap();
    X::ftol_i32_low_masked(X::mul(X::load_i32(radius.wrapping_mul(60)), scale)).wrapping_neg()
}
pub fn generate_type16_mask(radius: i32, stage: u8) -> Option<Vec<u8>> {
    let descriptor = type16_mask_descriptor(stage)?;

    let r = type16_circle_radius(radius).wrapping_add(i32::from(descriptor.mask_index - 64));
    let mut scratch = vec![0; 256 * 256];
    if r >= 0 {
        crate::render::combat_light::fill_midpoint_circle(&mut scratch, r, descriptor.peak);
    }
    let mut mask = vec![0; 256 * 128];
    for y in 0..128 {
        mask[y * 256..(y + 1) * 256].copy_from_slice(&scratch[y * 2 * 256..(y * 2 + 1) * 256]);
    }
    Some(mask)
}
#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
}
