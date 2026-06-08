use super::*;

use crate::assets::hva_file::HvaFile;
use crate::assets::pal_file::{Color, Palette};
use crate::assets::vpl_file::VplFile;

#[test]
#[ignore = "requires the recorded retail corpus; run the indexed retail-corpus profile"]
fn certify_hva_roundtrip_bytes() {
    certify_format("hva", |_, data| {
        let hva = HvaFile::from_bytes(data).map_err(|e| e.to_string())?;
        let sections = hva.section_count as usize;

        for (i, name) in hva.section_names.iter().enumerate() {
            let off = 24 + i * 16;
            let raw = &data[off..off + 16];
            let end = raw.iter().position(|&b| b == 0).unwrap_or(16);
            let expected = String::from_utf8_lossy(&raw[..end]);
            if name != &expected {
                return Err(format!("section {i}: name '{name}' != raw '{expected}'"));
            }
        }

        let matrices_start = 24 + sections * 16;
        for (m, matrix) in hva.transforms.iter().enumerate() {
            let base = matrices_start + m * 48;
            for (k, v) in matrix.iter().enumerate() {
                let off = base + k * 4;
                let raw = [data[off], data[off + 1], data[off + 2], data[off + 3]];
                if v.to_le_bytes() != raw {
                    return Err(format!(
                        "matrix {m} float {k}: {:?} != raw {raw:?} at offset {off}",
                        v.to_le_bytes()
                    ));
                }
            }
        }
        Ok(())
    });
}

#[test]
#[ignore = "requires the recorded retail corpus; run the indexed retail-corpus profile"]
fn certify_vpl_roundtrip_bytes() {
    certify_format("vpl", |_, data| {
        let vpl = VplFile::from_bytes(data).map_err(|e| e.to_string())?;
        let raw_first = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let raw_last = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let raw_sections = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        if vpl.first_remap != raw_first
            || vpl.last_remap != raw_last
            || vpl.num_sections != raw_sections
        {
            return Err(format!(
                "header ({}, {}, {}) != raw ({raw_first}, {raw_last}, {raw_sections})",
                vpl.first_remap, vpl.last_remap, vpl.num_sections
            ));
        }
        let pages = vpl.pages_slice();
        if pages.len() != raw_sections as usize {
            return Err(format!(
                "pages_slice().len() {} != raw num_sections {raw_sections}",
                pages.len()
            ));
        }
        for (p, page) in pages.iter().enumerate() {
            let off = 16 + 768 + p * 256;
            if page != &data[off..off + 256] {
                return Err(format!("page {p} differs from raw bytes at offset {off}"));
            }
        }
        Ok(())
    });
}

const KNOWN_NAMES: &[&str] = &[
    "rules.ini",
    "rulesmd.ini",
    "art.ini",
    "artmd.ini",
    "ai.ini",
    "aimd.ini",
    "sound.ini",
    "soundmd.ini",
    "eva.ini",
    "evamd.ini",
    "theme.ini",
    "thememd.ini",
    "ra2.csf",
    "ra2md.csf",
    "cameo.pal",
    "unittem.pal",
    "isotem.pal",
];

#[test]
#[ignore = "requires the recorded retail corpus; run the indexed retail-corpus profile"]
fn certify_mix_known_name_resolution() {
    let am = required_corpus();
    let mut failures: Vec<String> = Vec::new();
    for name in KNOWN_NAMES {
        match am.get_with_source_ref(name) {
            Some((data, source)) => {
                println!("RECORD: {name} -> {source} ({} bytes)", data.len());
            }
            None => failures.push(format!(
                "{name}: not resolved by any retail-built MIX index (CRC drift?)"
            )),
        }
    }
    assert!(
        failures.is_empty(),
        "mix name resolution: {} of {} known names failed:\n{}",
        failures.len(),
        KNOWN_NAMES.len(),
        failures.join("\n")
    );
}
