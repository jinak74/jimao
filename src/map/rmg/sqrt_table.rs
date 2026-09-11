const TABLE_VA: u32 = 0x0086_50BC;

const TABLE_LEN: usize = 16384;

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::util::native_x87::sqrt_approx_table_entry;
    use crate::util::retail_trig::executable::file_offset_of;

    fn retail_executable() -> Option<Vec<u8>> {
        let dir = std::env::var("RA2_DIR").ok()?;
        std::fs::read(std::path::Path::new(&dir).join("gamemd.exe")).ok()
    }

    #[test]
    #[ignore = "needs RA2_DIR pointing at a retail install"]
    fn the_computed_sqrt_table_matches_retail_entry_for_entry() {
        let Some(image) = retail_executable() else {
            panic!("RA2_DIR is unset or has no gamemd.exe — this check cannot run");
        };
        let base = file_offset_of(&image, TABLE_VA).expect("sqrt table is inside a mapped section");
        let bytes = image
            .get(base..base + TABLE_LEN * 4)
            .expect("sqrt table runs past the end of the image");

        let mut mismatches = Vec::with_capacity(TABLE_LEN);
        for index in 0..TABLE_LEN {
            let off = index * 4;
            let retail = u32::from_le_bytes(bytes[off..off + 4].try_into().expect("four bytes"));
            let computed = sqrt_approx_table_entry(index as u32);
            if computed != retail {
                mismatches.push((index, retail, computed));
            }
        }

        let report: Vec<String> = mismatches
            .iter()
            .take(5)
            .map(|(index, retail, computed)| {
                format!("entry {index}: retail {retail:#010x}, computed {computed:#010x}")
            })
            .collect();
        assert!(
            mismatches.is_empty(),
            "{} of {TABLE_LEN} entries differ from retail; first: {}",
            mismatches.len(),
            report.join("; ")
        );
    }
}
