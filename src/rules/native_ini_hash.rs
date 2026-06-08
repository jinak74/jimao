use crate::rules::ini_parser::IniFile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeIniHashes {

    pub rules: u32,

    pub ai: u32,

    pub art: u32,
}

impl NativeIniHashes {

    pub fn combined(&self) -> i32 {
        (self.art ^ self.ai ^ self.rules) as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeIniCrcs {

    pub rules_root: u32,

    pub modes: Vec<u32>,

    pub cooperative: Option<u32>,

    pub ai: u32,

    pub art: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeIni {
    RulesRoot,

    ModeRoster,

    Mode(i32),
    Cooperative,
    Ai,
    Art,
}

struct OriginalCrcs {
    rules_root: u32,
    modes: [u32; 9],
    cooperative: u32,
    ai: u32,
    art: u32,
}

const ORIGINAL: OriginalCrcs = OriginalCrcs {
    rules_root: 1_495_999_151,
    modes: [
        983_498_540,
        2_638_512_693,
        215_891_646,
        3_531_810_957,
        4_148_280_286,
        2_753_766_925,
        2_884_981_489,
        504_274_563,
        3_571_027_598,
    ],
    cooperative: 3_497_705_931,
    ai: 2_492_678_718,
    art: 4_072_061_547,
};

impl NativeIniCrcs {

    pub fn compute<'a>(
        rules_root: &IniFile,
        mode_inis: impl IntoIterator<Item = &'a IniFile>,
        cooperative: Option<&IniFile>,
        ai: &IniFile,
        art: &IniFile,
    ) -> Self {
        Self {
            rules_root: rules_root.native_crc(),
            modes: mode_inis.into_iter().map(IniFile::native_crc).collect(),
            cooperative: cooperative.map(IniFile::native_crc),
            ai: ai.digest_checked_crc(),

            art: crate::rules::art_data::art_native_crc(art),
        }
    }

    pub fn hashes(&self) -> NativeIniHashes {

        let rules = self
            .modes
            .iter()
            .fold(self.rules_root, |sum, mode| sum.wrapping_add(*mode))
            .wrapping_add(self.cooperative.unwrap_or(0));
        NativeIniHashes {
            rules,
            ai: self.ai,
            art: self.art,
        }
    }

    pub fn not_original(&self) -> Vec<NativeIni> {
        let mut differ = Vec::new();
        if self.rules_root != ORIGINAL.rules_root {
            differ.push(NativeIni::RulesRoot);
        }
        if self.modes.len() == ORIGINAL.modes.len() {
            differ.extend(
                (1..)
                    .zip(self.modes.iter().zip(ORIGINAL.modes))
                    .filter(|(_, (crc, original))| **crc != *original)
                    .map(|(id, _)| NativeIni::Mode(id)),
            );
        } else {
            differ.push(NativeIni::ModeRoster);
        }
        if self.cooperative != Some(ORIGINAL.cooperative) {
            differ.push(NativeIni::Cooperative);
        }
        if self.ai != ORIGINAL.ai {
            differ.push(NativeIni::Ai);
        }
        if self.art != ORIGINAL.art {
            differ.push(NativeIni::Art);
        }
        differ
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::{NativeIni, NativeIniCrcs};
    use crate::rules::ini_parser::IniFile;

    fn retail(name: &str) -> Option<IniFile> {
        let bytes = crate::rules::retail_ini_fixture::retail_ini_bytes(&name.to_ascii_lowercase())
            .or_else(|| crate::rules::retail_ini_fixture::retail_ini_bytes(name))?;
        Some(IniFile::from_bytes(&bytes).expect("retail INI"))
    }

}
