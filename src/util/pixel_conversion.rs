#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PixelConversionBounds {
    pub width: i32,
    pub height: i32,
}

impl Default for PixelConversionBounds {
    fn default() -> Self {

        Self {
            width: 472,
            height: 448,
        }
    }
}

impl PixelConversionBounds {

    pub fn offset_to_leptons(self, x: i32, y: i32) -> (i32, i32) {
        if x >= self.width || y >= self.height {
            return (0, 0);
        }
        Self::isometric_pixel_to_leptons(x, y)
    }

    pub fn isometric_pixel_to_leptons(x: i32, y: i32) -> (i32, i32) {
        let scale = |k: i64| ((4_473_959 * k) / 1_048_576) as i32;
        let (x, y) = (i64::from(x), i64::from(y));
        (scale(x + 2 * y), scale(2 * y - x))
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_signed_and_do_not_clamp_negative_offsets() {
        let bounds = PixelConversionBounds {
            width: 640,
            height: 480,
        };
        assert_eq!(bounds.offset_to_leptons(30, 15), (256, 0));
        assert_ne!(bounds.offset_to_leptons(639, 479), (0, 0));
        assert_eq!(bounds.offset_to_leptons(640, 0), (0, 0));
        assert_eq!(bounds.offset_to_leptons(0, 480), (0, 0));

        assert_eq!(
            bounds.offset_to_leptons(-16_777_217, -16_777_219),
            (-214_750_061, -71_583_365)
        );

        let _ = bounds.offset_to_leptons(i32::MIN, i32::MIN);
    }
}
