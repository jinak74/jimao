#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use crate::assets::error::AssetError;

const PALETTE_COLOR_COUNT: usize = 256;

const PAL_FILE_SIZE: usize = PALETTE_COLOR_COUNT * 3;

const HOUSE_COLOR_START: usize = 16;

const HOUSE_COLOR_COUNT: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

#[derive(Debug, Clone)]
pub struct Palette {
    colors: [Color; PALETTE_COLOR_COUNT],
}

impl Palette {

    pub fn from_bytes(data: &[u8]) -> Result<Self, AssetError> {
        if data.len() != PAL_FILE_SIZE {
            return Err(AssetError::InvalidPalSize {
                expected: PAL_FILE_SIZE,
                actual: data.len(),
            });
        }
        Ok(Self::from_rgb(|index| {
            let base = usize::from(index) * 3;
            [data[base] << 2, data[base + 1] << 2, data[base + 2] << 2]
        }))
    }

    pub fn from_rgb(mut rgb: impl FnMut(u8) -> [u8; 3]) -> Self {
        Self {
            colors: std::array::from_fn(|index| {
                let [r, g, b] = rgb(index as u8);
                Color::rgb(r, g, b)
            }),
        }
    }

    pub fn color(&self, index: u8) -> Color {
        self.colors[usize::from(index)]
    }

    pub fn colors(&self) -> &[Color; PALETTE_COLOR_COUNT] {
        &self.colors
    }

    pub fn with_house_colors(&self, house_colors: &[Color; HOUSE_COLOR_COUNT]) -> Palette {
        let mut remapped: Palette = self.clone();
        for (slot, color) in remapped.colors
            [HOUSE_COLOR_START..HOUSE_COLOR_START + HOUSE_COLOR_COUNT]
            .iter_mut()
            .zip(house_colors)
        {
            *slot = Color::rgb(color.r, color.g, color.b);
        }
        remapped
    }

    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        let mut bytes: Vec<u8> = Vec::with_capacity(PALETTE_COLOR_COUNT * 4);
        for color in &self.colors {
            bytes.push(color.r);
            bytes.push(color.g);
            bytes.push(color.b);
            bytes.push(color.a);
        }
        bytes
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn gsi_02_13_palette_uses_native_component_shift() {
        let mut data: Vec<u8> = vec![0u8; PAL_FILE_SIZE];
        data[3] = 63;
        data[4] = 31;
        data[5] = 1;

        let pal: Palette = Palette::from_bytes(&data).expect("Should parse valid palette");

        assert_eq!(pal.color(1), Color::rgb(252, 124, 4));
    }

    #[test]
    fn every_entry_decodes_opaque_including_raw_magenta() {
        let mut data: Vec<u8> = vec![0u8; PAL_FILE_SIZE];
        data[..3].copy_from_slice(&[63, 0, 63]);
        data[204 * 3..204 * 3 + 3].copy_from_slice(&[63, 0, 63]);

        let rgba = Palette::from_bytes(&data).expect("parse").to_rgba_bytes();

        assert_eq!(&rgba[..4], &[252, 0, 252, 255]);
        assert_eq!(&rgba[204 * 4..205 * 4], &[252, 0, 252, 255]);
        assert!(rgba.chunks_exact(4).all(|entry| entry[3] == 255));
    }

    #[test]
    fn test_house_color_remap() {
        let data: Vec<u8> = vec![0u8; PAL_FILE_SIZE];
        let pal: Palette = Palette::from_bytes(&data).expect("Should parse");

        let red_house: [Color; HOUSE_COLOR_COUNT] = [Color::rgb(255, 0, 0); HOUSE_COLOR_COUNT];
        let remapped: Palette = pal.with_house_colors(&red_house);

        for i in HOUSE_COLOR_START..(HOUSE_COLOR_START + HOUSE_COLOR_COUNT) {
            assert_eq!(remapped.colors()[i], Color::rgb(255, 0, 0));
        }

        assert_eq!(remapped.color(0), Color::rgb(0, 0, 0));
        assert_eq!(remapped.color(32), Color::rgb(0, 0, 0));
    }
}
