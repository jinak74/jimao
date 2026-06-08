pub(crate) const FAMILY: &str = "JIMAO Interface";
pub(crate) const REGULAR: &[u8] = include_bytes!("../fonts/JimaoInterface-Regular.ttf");
pub(crate) const BOLD: &[u8] = include_bytes!("../fonts/JimaoInterface-Bold.ttf");
pub(crate) const FACES: &[&[u8]] = &[REGULAR, BOLD];

pub(crate) const BASELINE: f32 = 13.0;

pub(crate) const CAP_HEIGHT: f32 = 9.0;

pub(crate) const LATIN_SIZE: f32 = 12.6;
pub(crate) const LATIN_WEIGHT: f32 = 700.0;
pub(crate) const LATIN_WIDTH_PERCENT: f32 = 82.0;

pub(crate) const CJK_SIZE: f32 = 15.0;
pub(crate) const CJK_WEIGHT: f32 = 400.0;

pub(crate) const OTHER_WEIGHT: f32 = 600.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TextClass {
    Latin,
    Cjk,
    Other(f32),
}

impl TextClass {
    pub(crate) fn of(c: char) -> Self {
        let cp = c as u32;
        if crate::i18n::is_cjk_sized(cp) {
            return Self::Cjk;
        }
        match cp {
            0x0600..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Self::Other(14.0),

            0x0590..=0x05FF | 0xFB1D..=0xFB4F => Self::Other(13.4),

            0x0900..=0x0DFF | 0x0E00..=0x0FFF | 0x1000..=0x109F | 0x1780..=0x17FF => {
                Self::Other(13.4)
            }

            0x0530..=0x058F
            | 0x10A0..=0x10FF
            | 0x1200..=0x139F
            | 0x1C90..=0x1CBF
            | 0x2D00..=0x2D2F
            | 0x2D80..=0x2DDF
            | 0xAB00..=0xAB2F => Self::Other(13.0),
            _ => Self::Latin,
        }
    }

    pub(crate) fn size(self) -> f32 {
        match self {
            Self::Latin => LATIN_SIZE,
            Self::Cjk => CJK_SIZE,
            Self::Other(size) => size,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_weights_cover_every_modern_hangul_syllable_and_printable_ascii() {
        for &data in FACES {
            let font = swash::FontRef::from_index(data, 0).expect("bundled OpenType face");
            let glyphs = font.charmap();
            let locale_characters = [
                include_str!("../../i18n/jimao.en.ini"),
                include_str!("../../i18n/jimao.ko.ini"),
            ]
            .into_iter()
            .flat_map(str::chars)
            .filter(|&character| !character.is_whitespace() && character != '\u{feff}');
            for character in (' '..='~')
                .chain('\u{ac00}'..='\u{d7a3}')
                .chain(locale_characters)
            {
                assert_ne!(glyphs.map(character), 0, "no glyph for {character}");
            }
        }
    }
}
