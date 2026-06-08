#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use crate::assets::mix_archive::MixArchive;
use crate::assets::shp_file::ShpFile;

pub fn detect_format(data: &[u8]) -> Option<&'static str> {
    if data.len() < 4 {
        return None;
    }

    if &data[0..4] == b" FSC" {
        return Some("csf");
    }
    if &data[0..4] == b"fonT" {
        return Some("fnt");
    }
    if data.len() >= 16 && &data[0..16] == b"Voxel Animation\0" {
        return Some("vxl");
    }

    if &data[0..3] == b"BIK" {
        return None;
    }

    if &data[0..4] == b"FORM" {
        return None;
    }

    if data.len() >= 128
        && data[0] == 0x0A
        && data[1] <= 5
        && data[2] == 1
        && matches!(data[3], 1 | 2 | 4 | 8)
    {
        return Some("pcx");
    }

    if matches!(data[0], b'[' | b';') {
        return None;
    }

    if data[0].is_ascii_alphabetic() && data.iter().take(32).all(|b| *b != 0) {
        return None;
    }

    if data.len() >= 16 {
        let tile_w = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        let tile_h = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
        if tile_w == 60 && tile_h == 30 {
            return Some("tmp");
        }
    }

    if data.len() >= 8 && data[0] == 0 && data[1] == 0 {
        let w = u16::from_le_bytes([data[2], data[3]]);
        let h = u16::from_le_bytes([data[4], data[5]]);
        let frames = u16::from_le_bytes([data[6], data[7]]);
        if (1..=2048).contains(&w)
            && (1..=2048).contains(&h)
            && (1..=10000).contains(&frames)
            && data.len() >= 8 + (frames as usize) * 24
            && (!MixArchive::looks_like_mix(data) || ShpFile::from_bytes(data).is_ok())
        {
            return Some("shp");
        }
    }

    if data.len() >= 12 {
        let format_byte = data[11];
        let sample_rate = u16::from_le_bytes([data[0], data[1]]);
        if (format_byte == 1 || format_byte == 99)
            && matches!(sample_rate, 8000 | 11025 | 22050 | 44100 | 48000)
        {
            return Some("aud");
        }
    }

    if data.len() >= 16 + 768 {
        let first_remap = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let last_remap = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let num_sections = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        if first_remap < 256
            && last_remap < 256
            && first_remap <= last_remap
            && (16..=512).contains(&num_sections)
            && data.len() == 16 + 768 + (num_sections as usize) * 256
        {
            return Some("vpl");
        }
    }

    if data.len() == 768 {
        return Some("pal");
    }

    if data.len() >= 24 {
        let frame_count = u32::from_le_bytes([data[16], data[17], data[18], data[19]]) as usize;
        let section_count = u32::from_le_bytes([data[20], data[21], data[22], data[23]]) as usize;
        if frame_count > 0
            && (1..=200).contains(&section_count)
            && frame_count <= 1000
            && data.len() == 24 + section_count * 16 + frame_count * section_count * 48
        {
            return Some("hva");
        }
    }

    None
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn palette_whose_first_colour_is_black_is_a_palette() {

        let pal = [0u8; 768];
        assert!(MixArchive::looks_like_mix(&pal));
        assert_eq!(detect_format(&pal), Some("pal"));
    }

    #[test]
    fn shp_whose_header_reads_as_a_mix_is_an_shp() {

        let mut shp = vec![0u8; 8 + 24 + 8];
        shp[2..4].copy_from_slice(&4u16.to_le_bytes());
        shp[4..6].copy_from_slice(&2u16.to_le_bytes());
        shp[6..8].copy_from_slice(&1u16.to_le_bytes());
        shp[12..14].copy_from_slice(&4u16.to_le_bytes());
        shp[14..16].copy_from_slice(&2u16.to_le_bytes());
        shp[28..32].copy_from_slice(&32u32.to_le_bytes());
        assert!(MixArchive::looks_like_mix(&shp));
        assert_eq!(detect_format(&shp), Some("shp"));
    }

    #[test]
    fn nested_mix_passing_the_shp_header_test_stays_unclassified() {

        let mut mix = Vec::new();
        mix.extend_from_slice(&0u16.to_le_bytes());
        mix.extend_from_slice(&1u16.to_le_bytes());
        mix.extend_from_slice(&2u16.to_le_bytes());
        mix.extend_from_slice(&2u32.to_le_bytes());
        for (id, offset) in [(0x0001_0001u32, 1u32), (0x0002_0002, 0)] {
            mix.extend_from_slice(&id.to_le_bytes());
            mix.extend_from_slice(&offset.to_le_bytes());
            mix.extend_from_slice(&1u32.to_le_bytes());
        }
        mix.extend_from_slice(&[7, 9]);
        mix.extend_from_slice(&[0; 20]);
        assert!(MixArchive::from_bytes(mix.clone()).is_ok());
        assert_eq!(detect_format(&mix), None);
    }
}
