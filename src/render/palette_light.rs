use crate::map::lighting::CellLightGrid;

pub(crate) fn house_color_rgb(
    ramps: &crate::rules::house_colors::HouseColorRamps,
    index: crate::rules::house_colors::HouseColorIndex,
) -> [u8; 3] {
    let color = ramps.ramp(index)[0];
    let word =
        PaletteLight::color_scheme([1000; 3], 1000).rgb565([color.r, color.g, color.b], 16, 127);
    crate::render::native_surface_format::RGB565.unpack_rgb8(word)
}

pub(crate) fn house_laser_rgb(
    ramps: &crate::rules::house_colors::HouseColorRamps,
    index: crate::rules::house_colors::HouseColorIndex,
) -> [u8; 3] {
    normalized_house_laser_rgb(house_color_rgb(ramps, index))
}

fn normalized_house_laser_rgb(rgb: [u8; 3]) -> [u8; 3] {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53, sqrt_approx_f32};

    let normalize = |[r, g, b]: [f64; 3]| {
        let squared = b * b + g * g + r * r;
        let squared = X87Chop53::load_f64(NativeF64Bits::from_bits(squared.to_bits()))
            .expect("house color squares are finite");
        let root = f64::from(f32::from_bits(
            sqrt_approx_f32(squared)
                .expect("house color magnitude is finite")
                .bits(),
        ));
        if root == 0.0 {
            ([255.0; 3], false)
        } else {
            (
                [r, g, b].map(|channel| (channel * 240.0 / root).min(255.0)),
                true,
            )
        }
    };
    let (mut channels, nonzero) = normalize(rgb.map(f64::from));
    if nonzero {
        channels = channels.map(|channel| if channel < 96.0 { 0.0 } else { channel });
    }

    normalize(channels).0.map(|channel| channel as u8)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PaletteLight(pub [u32; 4]);

impl PaletteLight {
    pub fn new(rgb_milli: [i32; 3], rows: u32, brightness: i32, color_scheme: bool) -> Self {
        assert!(matches!(rows, 1 | 27 | 53));
        let rgb = rgb_milli.map(native_scale16);
        Self([
            rgb[0] | (rows << 24),
            rgb[1] | (u32::from(color_scheme) << 31),
            rgb[2],
            brightness as u32,
        ])
    }

    pub fn cell(grid: &CellLightGrid, cell: (u16, u16), top: bool) -> Self {
        let (rgb, rows, brightness) =
            grid.cell_light_at(cell)
                .map_or(([1000; 3], 53, 1000), |light| {
                    (
                        grid.palette_rgb(light.profile_id),
                        grid.palette_rows(light.profile_id),
                        if top {
                            light.top_scalar
                        } else {
                            light.common_scalar
                        },
                    )
                });
        Self::new(rgb, rows, brightness, false)
    }

    pub fn color_scheme(rgb_milli: [i32; 3], brightness: i32) -> Self {
        Self::new(rgb_milli, 53, brightness, true)
    }

    pub fn plain(rows: u32, brightness: i32) -> Self {
        assert!(matches!(rows, 1 | 53));
        Self([
            65536 | (rows << 24),
            65536 | (1 << 30),
            65536,
            brightness as u32,
        ])
    }

    pub fn with_brightness(mut self, brightness: i32) -> Self {
        self.0[3] = brightness as u32;
        self
    }

    pub fn with_colour_word(mut self, word: u16) -> Self {
        let word = u32::from(word);
        self.0[0] = self.0[0] & !(0x1F << 18) | (word >> 11 & 0x1F) << 18;
        self.0[1] = self.0[1] & !(0x3F << 18) | (word >> 5 & 0x3F) << 18;
        self.0[2] = self.0[2] & !(0x1F << 18) | (word & 0x1F) << 18;
        self
    }

    pub fn colour_word(self) -> u16 {
        ((self.0[0] >> 18 & 0x1F) << 11 | (self.0[1] >> 18 & 0x3F) << 5 | (self.0[2] >> 18 & 0x1F))
            as u16
    }

    pub fn rows(self) -> u32 {
        self.0[0] >> 24
    }
    pub fn brightness(self) -> i32 {
        self.0[3] as i32
    }

    pub fn rgb565(self, rgb: [u8; 3], source_index: u8, a: u8) -> u16 {
        let n = self.rows();
        assert!(n != 0, "precomposed RGBA has no native palette");
        if source_index == 0 && self.0[1] & (1 << 30) == 0 {
            return 0;
        }
        let row = native_row(self.brightness(), a, n);
        let mask = self.0[1] >> 31 != 0 && (240..=254).contains(&source_index);
        let scale = if mask {
            let d = (n * 30 / 200).saturating_sub(1).min((n - 1) / 2);
            [if n > 1 && row <= d {
                row * 65536 / d
            } else {
                65536
            }; 3]
        } else {
            [self.0[0], self.0[1], self.0[2]].map(|s| {
                let base = s & 0x3ffff;
                if n == 1 {
                    base
                } else {
                    base * 2 * row / (n - 1)
                }
            })
        };
        let lit: [u32; 3] = std::array::from_fn(|i| {
            if self.0[1] & (1 << 30) != 0 {
                ((u32::from(rgb[i]) * scale[i]) >> 16).min(255)
            } else {
                ((u32::from(rgb[i]) * (scale[i] >> 4)) >> 12).min(255)
            }
        });
        let word = (((lit[0] >> 3) << 11) | ((lit[1] >> 2) << 5) | (lit[2] >> 3)) as u16;

        if source_index == 0 {
            word
        } else {
            word | self.colour_word()
        }
    }
}

pub fn native_scale16(light_milli: i32) -> u32 {
    let light = light_milli.clamp(0, 2000) as u32;
    (light * 65536).saturating_sub(1) / 1000
}

pub fn native_row(brightness: i32, a: u8, rows: u32) -> u32 {
    let q = ((i64::from(brightness.max(0)) * 261) >> 11).min(254) as u32;
    (u32::from(a) * q * (rows - 1) / 32258).min(rows - 1)
}

pub(crate) fn shader_source(body: &str) -> String {
    let profile = super::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;

    let linear = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|&byte| {
                format!(
                    "{:?}",
                    super::area_scale::srgb_to_linear(f32::from(byte) / 255.0)
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "const RETAIL_FIVE_LINEAR = array<f32,32>({});\n\
         const RETAIL_SIX_LINEAR = array<f32,64>({});\n{}\n{}",
        linear(&profile.five_bit),
        linear(&profile.six_bit),
        include_str!("palette_light.wgsl"),
        body
    )
}

#[cfg(test)]
pub(crate) struct NativePaletteFixture {
    pub rows: u32,
    pub rgb: [i32; 3],
    pub house: bool,
    pub plain: bool,
    pub bytes: &'static [u8],
}
