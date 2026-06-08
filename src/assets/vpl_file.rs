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
use crate::util::read_helpers::read_u32_le;

const VPL_MIN_SIZE: usize = 16 + 768;

#[derive(Debug)]
pub struct VplFile {

    pub first_remap: u32,

    pub last_remap: u32,

    pub num_sections: u32,

    pages: Vec<[u8; 256]>,
}

impl VplFile {

    pub fn from_bytes(data: &[u8]) -> Result<Self, AssetError> {
        let malformed = |detail: String| AssetError::ParseError {
            format: "VPL".to_string(),
            detail,
        };

        let (Some(first_remap), Some(last_remap), Some(num_sections), Some(page_data)) = (
            read_u32_le(data, 0),
            read_u32_le(data, 4),
            read_u32_le(data, 8),
            data.get(VPL_MIN_SIZE..),
        ) else {
            return Err(malformed(format!(
                "File too small: {} bytes (need at least {})",
                data.len(),
                VPL_MIN_SIZE
            )));
        };

        let (all_pages, _) = page_data.as_chunks::<256>();
        let Some(pages) = all_pages.get(..num_sections as usize) else {
            return Err(malformed(format!(
                "File too small for {} sections: {} bytes hold {}",
                num_sections,
                data.len(),
                all_pages.len()
            )));
        };
        let pages: Vec<[u8; 256]> = pages.to_vec();

        Ok(VplFile {
            first_remap,
            last_remap,
            num_sections,
            pages,
        })
    }

    pub fn pages_slice(&self) -> &[[u8; 256]] {
        &self.pages
    }

    pub fn get_palette_index(&self, page: u8, color: u8) -> u8 {
        if self.pages.is_empty() {
            return color;
        }
        let page_idx: usize = (page as usize).min(self.pages.len() - 1);
        self.pages[page_idx][color as usize]
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    fn make_test_vpl() -> Vec<u8> {
        let mut data: Vec<u8> = Vec::new();

        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&31u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        data.extend_from_slice(&[0u8; 768]);

        let page0: Vec<u8> = (0..=255u8).collect();
        data.extend_from_slice(&page0);

        data.extend_from_slice(&[42u8; 256]);
        data
    }

    #[test]
    fn test_lookup() {
        let vpl: VplFile = VplFile::from_bytes(&make_test_vpl()).expect("Should parse");

        assert_eq!(vpl.get_palette_index(0, 100), 100);

        assert_eq!(vpl.get_palette_index(1, 200), 42);

        assert_eq!(vpl.get_palette_index(5, 77), 42);
    }
}
