use crate::assets::pal_file::Color;
use crate::rules::color_scheme::{ColorSchemeEntry, hsv_to_rgb};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct HouseColorIndex(pub u8);

pub const NO_REMAP: HouseColorIndex = HouseColorIndex(255);

pub const RELATION_SELF: HouseColorIndex = HouseColorIndex(248);
pub const RELATION_ALLY: HouseColorIndex = HouseColorIndex(249);
pub const RELATION_ENEMY: HouseColorIndex = HouseColorIndex(250);

const RELATION_HUES: [[u8; 3]; 3] = [
    [170, 230, 255],
    [85, 230, 255],
    [0, 230, 255],
];

fn build_relation_ramps() -> [[Color; RAMP_SIZE]; 3] {
    RELATION_HUES.map(|hsv| build_scheme_ramp(hsv))
}

fn relation_hue(index: HouseColorIndex) -> Option<[u8; 3]> {
    if index == RELATION_SELF {
        Some(RELATION_HUES[0])
    } else if index == RELATION_ALLY {
        Some(RELATION_HUES[1])
    } else if index == RELATION_ENEMY {
        Some(RELATION_HUES[2])
    } else {
        None
    }
}

pub fn house_text_rgb(schemes: &[ColorSchemeEntry], color: HouseColorIndex) -> [u8; 3] {

    if let Some(hsv) = relation_hue(color) {
        return hsv_to_rgb(hsv);
    }
    crate::rules::color_scheme::scheme_hsv_by_entry(schemes, usize::from(color.0))
        .map_or([0xFF; 3], hsv_to_rgb)
}

const RAMP_SIZE: usize = 16;

pub const STRENGTH_MIN: u8 = 1;
pub const STRENGTH_MAX: u8 = 10;

pub const STRENGTH_RETAIL: u8 = STRENGTH_MIN;

#[rustfmt::skip]
const SATURATION_FACTOR_BITS: [u32; RAMP_SIZE] = [
    0x3F4422AA, 0x3F4B7F08, 0x3F5289B4, 0x3F591E6A,
    0x3F5F397A, 0x3F64C0EE, 0x3F69E0D7, 0x3F6E7DB7,
    0x3F7284E4, 0x3F76167A, 0x3F791E30, 0x3F7B9107,
    0x3F7D8284, 0x3F7EE5F9, 0x3F7FB848, 0x3F800000,
];

#[rustfmt::skip]
const VALUE_FACTOR_BITS: [u32; RAMP_SIZE] = [
    0x3F7B14BE, 0x3F68AA48, 0x3F5F397A, 0x3F54330F,
    0x3F47DE65, 0x3F3A37B6, 0x3F2B561A, 0x3F1B52BB,
    0x3F0A1E5D, 0x3EF050C4, 0x3ECACE62, 0x3EA3F505,
    0x3E780CBD, 0x3E25C58B, 0x3DA6522F, 0x250D3000,
];

fn scale_ramp_byte(source: u8, factor_bits: u32) -> u8 {
    let factor = f64::from(f32::from_bits(factor_bits));
    (factor * f64::from(source)).trunc() as u8
}

fn modulated_sv(hsv: [u8; 3], shade: usize) -> [u8; 2] {
    [
        scale_ramp_byte(hsv[1], SATURATION_FACTOR_BITS[shade]),
        scale_ramp_byte(hsv[2], VALUE_FACTOR_BITS[shade]),
    ]
}

pub fn build_scheme_ramp(hsv: [u8; 3]) -> [Color; RAMP_SIZE] {
    let h = hsv[0];
    let mut ramp = [Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    }; RAMP_SIZE];
    for (i, slot) in ramp.iter_mut().enumerate() {
        let [mod_s, mod_v] = modulated_sv(hsv, i);
        let [r, g, b] = hsv_to_rgb([h, mod_s, mod_v]);
        *slot = Color { r, g, b, a: 255 };
    }
    ramp
}

fn strength_fraction(strength: u8) -> f64 {
    let level = strength.clamp(STRENGTH_MIN, STRENGTH_MAX);
    f64::from(level - STRENGTH_MIN) / f64::from(STRENGTH_MAX - STRENGTH_MIN)
}

pub fn clamped_strength(value: i32) -> u8 {
    value.clamp(i32::from(STRENGTH_MIN), i32::from(STRENGTH_MAX)) as u8
}

const SATURATION_GAIN: f64 = 0.90;

const VALUE_GAIN: f64 = 0.35;

fn boosted_sv([saturation, value]: [u8; 2], fraction: f64) -> [u8; 2] {
    if fraction <= 0.0 {
        return [saturation, value];
    }
    let saturation = f64::from(saturation) * (1.0 + SATURATION_GAIN * fraction);
    let ratio = f64::from(value) / 255.0;
    let value = 255.0 * ratio.powf(1.0 / (1.0 + VALUE_GAIN * fraction));
    [round_byte(saturation), round_byte(value)]
}

fn round_byte(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

pub fn boosted_scheme_ramp(hsv: [u8; 3], strength: u8) -> [Color; RAMP_SIZE] {
    let fraction = strength_fraction(strength);
    if fraction <= 0.0 {
        return build_scheme_ramp(hsv);
    }
    let hue = hsv[0];
    let mut ramp = [Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    }; RAMP_SIZE];
    for (shade, slot) in ramp.iter_mut().enumerate() {
        let [saturation, value] = boosted_sv(modulated_sv(hsv, shade), fraction);
        let [r, g, b] = hsv_to_rgb([hue, saturation, value]);
        *slot = Color { r, g, b, a: 255 };
    }
    ramp
}

pub const DEFAULT_SCHEME_ENTRY: usize = 2;

static FALLBACK_RAMP: [Color; RAMP_SIZE] = [Color {
    r: 180,
    g: 180,
    b: 180,
    a: 255,
}; RAMP_SIZE];

#[derive(Debug)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct HouseColorRamps {

    schemes: Vec<[u8; 3]>,

    ramps: Vec<[Color; RAMP_SIZE]>,

    strength: u8,

    relation_ramps: [[Color; RAMP_SIZE]; 3],
}

impl Default for HouseColorRamps {
    fn default() -> Self {
        Self {
            schemes: Vec::new(),
            ramps: Vec::new(),
            strength: STRENGTH_RETAIL,
            relation_ramps: build_relation_ramps(),
        }
    }
}

impl HouseColorRamps {

    pub fn from_schemes(schemes: &[ColorSchemeEntry]) -> Self {
        let strength = STRENGTH_RETAIL;
        Self {
            schemes: schemes.iter().map(|s| s.hsv).collect(),
            ramps: schemes
                .iter()
                .map(|s| boosted_scheme_ramp(s.hsv, strength))
                .collect(),
            strength,
            relation_ramps: build_relation_ramps(),
        }
    }

    pub fn strength(&self) -> u8 {
        self.strength
    }

    pub fn set_strength(&mut self, strength: u8) {
        let strength = strength.clamp(STRENGTH_MIN, STRENGTH_MAX);
        if strength == self.strength {
            return;
        }
        self.strength = strength;
        for (slot, hsv) in self.ramps.iter_mut().zip(&self.schemes) {
            *slot = boosted_scheme_ramp(*hsv, strength);
        }
    }

    pub fn ramp(&self, index: HouseColorIndex) -> &[Color; RAMP_SIZE] {
        if index == RELATION_SELF {
            return &self.relation_ramps[0];
        }
        if index == RELATION_ALLY {
            return &self.relation_ramps[1];
        }
        if index == RELATION_ENEMY {
            return &self.relation_ramps[2];
        }
        if index != NO_REMAP
            && let Some(r) = self.ramps.get(index.0 as usize)
        {
            return r;
        }
        self.ramps
            .get(DEFAULT_SCHEME_ENTRY)
            .unwrap_or(&FALLBACK_RAMP)
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn house_color_ramps_indexes_by_entry_and_falls_back() {
        let mk = |name: &str, hsv: [u8; 3]| ColorSchemeEntry {
            name: name.into(),
            hsv,
        };
        let schemes = vec![
            mk("A", [0, 230, 255]),
            mk("B", [153, 214, 212]),
            mk("C", [0, 0, 240]),
        ];
        let table = HouseColorRamps::from_schemes(&schemes);
        assert_eq!(
            table.ramp(HouseColorIndex(1)),
            &build_scheme_ramp([153, 214, 212])
        );

        assert_eq!(table.ramp(NO_REMAP), table.ramp(HouseColorIndex(2)));
        assert_eq!(
            table.ramp(HouseColorIndex(99)),
            table.ramp(HouseColorIndex(2))
        );
    }

    #[test]
    fn gsi_02_13_build_scheme_ramp_matches_native_intermediate_modulation() {
        type Case = (&'static str, [u8; 3], [[u8; 2]; RAMP_SIZE]);
        #[rustfmt::skip]
        let cases: &[Case] = &[
            ("Gold", [43, 239, 255], [
                [183,250],[189,231],[196,222],[202,211],
                [208,199],[213,185],[218,170],[222,154],
                [226,137],[229,119],[232,101],[234,81],
                [236,61],[237,41],[238,20],[239,0],
            ]),
            ("DarkBlue", [153, 214, 212], [
                [163,207],[170,192],[175,184],[181,175],
                [186,165],[191,154],[195,141],[199,128],
                [202,114],[205,99],[208,83],[210,67],
                [211,51],[213,34],[213,17],[214,0],
            ]),
        ];
        for (name, hsv, expected) in cases {
            for (shade, expected_pair) in expected.iter().enumerate() {
                assert_eq!(
                    modulated_sv(*hsv, shade),
                    *expected_pair,
                    "{name} shade {shade}"
                );
            }
        }
    }

    #[test]
    fn gsi_02_13_build_scheme_ramp_matches_golden_stock_values() {
        type Case = (&'static str, [u8; 3], [[u8; 3]; 16]);
        #[rustfmt::skip]
        let cases: &[Case] = &[
            ("Gold", [43, 239, 255], [
                [248,250,70],[229,231,59],[220,222,51],[209,211,43],
                [197,199,36],[183,185,30],[168,170,24],[152,154,19],
                [135,137,15],[118,119,12],[100,101,9],[80,81,6],
                [60,61,4],[40,41,2],[19,20,1],[0,0,0],
            ]),
            ("DarkRed", [0, 230, 255], [
                [250,77,77],[231,66,66],[222,57,57],[211,49,49],
                [199,42,42],[185,36,36],[170,30,30],[154,24,24],
                [137,20,20],[119,15,15],[101,12,12],[81,9,9],
                [61,6,6],[41,4,4],[20,2,2],[0,0,0],
            ]),
            ("DarkBlue", [153, 214, 212], [
                [74,128,207],[64,115,192],[57,108,184],[50,100,175],
                [44,93,165],[38,85,154],[33,76,141],[28,68,128],
                [23,59,114],[19,51,99],[15,42,83],[11,33,67],
                [8,25,51],[5,17,34],[2,8,17],[0,0,0],
            ]),
        ];
        for (name, hsv, expected) in cases {
            let r = build_scheme_ramp(*hsv);
            for (i, exp) in expected.iter().enumerate() {
                assert_eq!([r[i].r, r[i].g, r[i].b], *exp, "{name} shade {i}");
            }
        }
    }

    fn ramp_luma(ramp: &[Color; RAMP_SIZE], shade: usize) -> f64 {
        0.299 * f64::from(ramp[shade].r)
            + 0.587 * f64::from(ramp[shade].g)
            + 0.114 * f64::from(ramp[shade].b)
    }

    fn scheme(name: &str, hsv: [u8; 3]) -> ColorSchemeEntry {
        ColorSchemeEntry {
            name: name.into(),
            hsv,
        }
    }

    #[test]
    fn retail_strength_reproduces_every_retail_shade() {
        let mut table = HouseColorRamps::from_schemes(&[scheme("DarkRed", [0, 230, 255])]);
        let retail = build_scheme_ramp([0, 230, 255]);
        assert_eq!(table.strength(), STRENGTH_RETAIL);
        assert_eq!(table.ramp(HouseColorIndex(0)), &retail);

        table.set_strength(STRENGTH_MAX);
        assert_ne!(table.ramp(HouseColorIndex(0)), &retail);

        table.set_strength(STRENGTH_RETAIL);
        assert_eq!(table.ramp(HouseColorIndex(0)), &retail);
    }

    #[test]
    fn boosted_sv_saturates_and_lifts_value() {
        assert_eq!(boosted_sv([180, 140], 0.0), [180, 140]);
        let [dark_saturation, dark_value] = boosted_sv([180, 100], 1.0);
        assert!(dark_saturation > 180, "a dark shade grows more saturated");
        assert!(dark_value > 100, "a dark shade rises toward the bright end");
        let [light_saturation, light_value] = boosted_sv([180, 200], 1.0);
        assert!(light_saturation > 180);
        assert!(light_value > 200, "a light shade grows brighter still");

        let [grey_saturation, _] = boosted_sv([24, 200], 1.0);
        assert!(
            grey_saturation < 60,
            "a faint tint stays faint, not {}",
            grey_saturation
        );
    }

    #[test]
    fn strength_keeps_the_band_falloff() {
        let retail = build_scheme_ramp([0, 230, 255]);
        let boosted = boosted_scheme_ramp([0, 230, 255], STRENGTH_MAX);
        for shade in 1..RAMP_SIZE {
            assert!(
                ramp_luma(&boosted, shade) <= ramp_luma(&boosted, shade - 1),
                "shade {shade} stays at or below its brighter neighbour"
            );
        }
        assert!(
            boosted[0].r >= retail[0].r,
            "the bright end keeps its strongest channel"
        );
        assert!(
            ramp_luma(&boosted, RAMP_SIZE - 1) < 0.1 * ramp_luma(&boosted, 0),
            "the darkest shade stays a shadow"
        );
    }

    #[test]
    fn strength_never_moves_the_hue() {
        let boosted = boosted_scheme_ramp([0, 230, 255], STRENGTH_MAX);
        for (shade, color) in boosted.iter().enumerate().take(RAMP_SIZE - 1) {
            assert!(
                color.r >= color.g && color.g >= color.b,
                "shade {shade} keeps the red band's channel order"
            );
        }
    }

    #[test]
    fn strength_is_clamped_to_the_supported_range() {
        let mut table = HouseColorRamps::from_schemes(&[scheme("DarkRed", [0, 230, 255])]);
        table.set_strength(0);
        assert_eq!(table.strength(), STRENGTH_MIN);
        table.set_strength(u8::MAX);
        assert_eq!(table.strength(), STRENGTH_MAX);
        assert_eq!(
            table.ramp(HouseColorIndex(0)),
            &boosted_scheme_ramp([0, 230, 255], STRENGTH_MAX)
        );
    }

    #[test]
    fn relation_color_bands_are_distinct_and_in_range() {

        for index in [RELATION_SELF, RELATION_ALLY, RELATION_ENEMY] {
            assert!(
                (index.0 as usize) + 1 < 256,
                "relation index {} must fit in the ramp texture",
                index.0
            );
        }
        let ramps = build_relation_ramps();
        let [self_r, ally_r, enemy_r] = &ramps;
        assert_ne!(self_r, ally_r, "self and ally bands must differ");
        assert_ne!(self_r, enemy_r, "self and enemy bands must differ");
        assert_ne!(ally_r, enemy_r, "ally and enemy bands must differ");

        for (name, ramp, primary) in [
            ("self", self_r, 2usize),
            ("ally", ally_r, 1),
            ("enemy", enemy_r, 0),
        ] {
            let channels = [ramp[0].r, ramp[0].g, ramp[0].b];
            let strongest = channels[primary];
            assert!(strongest >= 150, "{name} band's own channel is bright");
            for (channel, &value) in channels.iter().enumerate() {
                if channel != primary {
                    assert!(
                        u32::from(value) * 100 <= u32::from(strongest) * 45,
                        "{name} band mixes {value} of channel {channel} into {strongest} of \
                         its primary"
                    );
                }
            }
        }
    }

    #[test]
    fn ramp_resolves_relation_indices_without_scenario_colors() {
        let table = HouseColorRamps::default();
        assert_eq!(table.ramp(RELATION_SELF), &build_relation_ramps()[0]);
        assert_eq!(table.ramp(RELATION_ALLY), &build_relation_ramps()[1]);
        assert_eq!(table.ramp(RELATION_ENEMY), &build_relation_ramps()[2]);
    }

    #[test]
    fn relation_indices_colour_their_text() {
        let schemes: Vec<ColorSchemeEntry> = Vec::new();
        for (index, name) in [
            (RELATION_SELF, "self"),
            (RELATION_ALLY, "ally"),
            (RELATION_ENEMY, "enemy"),
        ] {
            let rgb = house_text_rgb(&schemes, index);
            assert_ne!(rgb, [0xFF; 3], "{name} must not fall back to white");
            assert_eq!(rgb, hsv_to_rgb(relation_hue(index).unwrap()));
        }
        let [self_rgb, ally_rgb, enemy_rgb] = [
            house_text_rgb(&schemes, RELATION_SELF),
            house_text_rgb(&schemes, RELATION_ALLY),
            house_text_rgb(&schemes, RELATION_ENEMY),
        ];
        assert!(self_rgb[2] >= self_rgb[0] && self_rgb[2] >= self_rgb[1]);
        assert!(ally_rgb[1] >= ally_rgb[0] && ally_rgb[1] >= ally_rgb[2]);
        assert!(enemy_rgb[0] >= enemy_rgb[1] && enemy_rgb[0] >= enemy_rgb[2]);
    }
}
