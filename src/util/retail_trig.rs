use crate::util::native_x87::{
    MaskedX87Chop53, MaskedX87Value, NativeF32Bits, NativeF64Bits, X87Chop53, X87Value,
};
use crate::util::sync::OnceLock;

#[cfg(any(test, feature = "test-support"))]
const TABLE_VA: u32 = 0x0084_F084;

#[cfg(test)]
pub const TABLE_LEN: usize = 0x2801;

const PERIOD: i32 = 0x2000;

const QUARTER: i32 = 0x800;

const SIN_CEILING: i32 = PERIOD - 1;
const COS_CEILING: i32 = PERIOD + QUARTER - 1;

#[cfg(test)]
const UNITS_PER_TURN: f64 = (2 * PERIOD) as f64;

#[cfg(test)]
pub const RETAIL_FNV1A64: u64 = 0x74ac_b749_b33d_5aa7;

#[cfg(any(test, feature = "test-support"))]
const ACOS_TABLE_VA: u32 = 0x0085_9094;

pub const ACOS_TABLE_LEN: usize = 0x1001;

#[cfg(test)]
pub const ACOS_RETAIL_FNV1A64: u64 = 0x9251_751b_f328_3bc1;

const ACOS_INDEX_SCALE: NativeF32Bits = NativeF32Bits::from_bits(0xc500_0000);

const ACOS_PI_HALF: NativeF64Bits = NativeF64Bits::from_bits(0x3ff9_21fb_5444_2d18);

#[derive(Debug, Clone)]
pub struct TrigTable {
    entries: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct AcosTable {
    entries: Vec<f32>,
}

impl TrigTable {

    pub fn embedded() -> &'static Self {
        static TABLE: OnceLock<TrigTable> = OnceLock::new();
        TABLE.get_or_init(|| Self {
            entries: crate::util::native_trig::RETAIL_SINE_TABLE
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&c| f32::from_le_bytes(c))
                .collect(),
        })
    }

    pub fn entry(&self, index: usize) -> f32 {
        self.entries[index]
    }

    pub fn sin(&self, angle_units: i32) -> f32 {
        self.entries[self.sin_index(angle_units)]
    }

    pub fn cos(&self, angle_units: i32) -> f32 {
        self.entries[self.cos_index(angle_units)]
    }

    pub fn sin_index(&self, angle_units: i32) -> usize {
        sin_index(angle_units) as usize
    }

    pub fn cos_index(&self, angle_units: i32) -> usize {
        cos_index(angle_units) as usize
    }

    pub fn sin_from_table(&self, radians: impl Into<MaskedX87Value>) -> X87Value {
        table_value(self.sin(from_table_units(radians)))
    }

    pub fn cos_from_table(&self, radians: impl Into<MaskedX87Value>) -> X87Value {
        table_value(self.cos(from_table_units(radians)))
    }
}

impl AcosTable {

    pub(crate) fn retail() -> &'static Self {
        static TABLE: OnceLock<AcosTable> = OnceLock::new();
        TABLE.get_or_init(|| Self {
            entries: (0..ACOS_TABLE_LEN)
                .map(|index| {
                    let angle = (index as f64 / 2048.0 - 1.0).asin();
                    let angle = X87Chop53::load_f64(NativeF64Bits::from_bits(angle.to_bits()))
                        .expect("an arcsine of [-1, 1] is finite");
                    let stored = X87Chop53::store_f32(angle).expect("|asin| <= pi/2 fits binary32");
                    f32::from_bits(stored.bits())
                })
                .collect(),
        })
    }

    #[cfg(test)]
    pub fn entry(&self, index: usize) -> f32 {
        self.entries[index]
    }

    pub(crate) fn acos_lookup(&self, argument: X87Value) -> (usize, X87Value) {
        let (index, angle) = self.asin_lookup(argument);
        (
            index,
            X87Chop53::sub(X87Chop53::load_f64(ACOS_PI_HALF).unwrap(), angle),
        )
    }

    pub(crate) fn asin_lookup(&self, argument: X87Value) -> (usize, X87Value) {
        let argument = X87Chop53::store_f64(argument)
            .and_then(X87Chop53::load_f64)
            .expect("AsinFromTable takes a finite double");
        let scaled = X87Chop53::mul(
            X87Chop53::add(argument, X87Chop53::load_i32(1)),
            X87Chop53::load_f32(ACOS_INDEX_SCALE).expect("finite binary32 scale"),
        );
        let index = X87Chop53::ftol_i32_low_masked(scaled).wrapping_neg() as usize;
        (index, table_value(self.entries[index]))
    }

    pub(crate) fn acos_lookup_nan(&self) -> X87Value {
        self.lookup_angle(0)
    }

    fn lookup_angle(&self, index: usize) -> X87Value {
        let entry = NativeF32Bits::from_bits(self.entries[index].to_bits());
        X87Chop53::sub(
            X87Chop53::load_f64(ACOS_PI_HALF).expect("finite binary64 pi/2"),
            X87Chop53::load_f32(entry).expect("finite Acos entry"),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    fn fnv1a64(&self) -> u64 {
        let mut hash = crate::util::fnv::FNV1A64_OFFSET_BASIS;
        for entry in &self.entries {
            hash = crate::util::fnv::fnv1a64_fold_bytes(hash, &entry.to_le_bytes());
        }
        hash
    }
}

fn fold(angle_units: i32) -> (i32, bool) {
    let raw = angle_units;
    let mut index = (raw / 2) & 0x8000_1FFFu32 as i32;
    let mut wrapped_negative = false;
    if index < 0 {
        let extended = index.wrapping_sub(1) | 0xFFFF_E000u32 as i32;
        index = extended.wrapping_add(1);
        if index < 0 {
            index = extended;
            wrapped_negative = true;
        }
    }
    (index, wrapped_negative)
}

fn sin_index(angle_units: i32) -> i32 {
    let (folded, wrapped) = fold(angle_units);
    let mut index = if wrapped {
        folded.wrapping_add(PERIOD + 1)
    } else {
        folded
    };
    if angle_units & 1 != 0 && index < SIN_CEILING {
        index += 1;
    }
    index
}

fn cos_index(angle_units: i32) -> i32 {
    let (folded, wrapped) = fold(angle_units);
    let mut index = if wrapped {
        folded.wrapping_add(PERIOD + QUARTER + 1)
    } else {
        folded + QUARTER
    };
    if angle_units & 1 != 0 && index < COS_CEILING {
        index += 1;
    }
    index
}

const UNITS_PER_RADIAN_F32: u32 = 0x4522_F983;

fn from_table_units(radians: impl Into<MaskedX87Value>) -> i32 {

    let scale = MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(UNITS_PER_RADIAN_F32));
    MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::mul(radians.into(), scale))
}

fn table_value(entry: f32) -> X87Value {
    X87Chop53::load_f32(NativeF32Bits::from_bits(entry.to_bits()))
        .unwrap_or_else(|_| X87Chop53::load_i32(0))
}

#[cfg(all(test, any(tests_util, tests_map)))]
pub(crate) mod executable;
#[cfg(all(test, tests_util))]
mod executable_tests;

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn retail_executable() -> Option<Vec<u8>> {
        let dir = std::env::var("RA2_DIR").ok()?;
        std::fs::read(std::path::Path::new(&dir).join("gamemd.exe")).ok()
    }

    #[test]
    fn a_full_turn_returns_to_the_same_index_for_even_angles() {
        let turn = UNITS_PER_TURN as i32;
        for raw in (-8_000..8_000).step_by(2) {
            assert_eq!(
                sin_index(raw),
                sin_index(raw + turn),
                "even angle {raw} and {} disagree a full turn apart",
                raw + turn
            );
        }
    }

    #[test]
    fn odd_negative_angles_are_asymmetric_across_a_turn() {
        let turn = UNITS_PER_TURN as i32;
        assert_eq!(sin_index(-7997) - sin_index(-7997 + turn), 1);
    }

    #[test]
    fn the_checked_sine_copy_is_the_retail_table() {
        let bytes = crate::util::native_trig::RETAIL_SINE_TABLE;
        assert_eq!(bytes.len(), TABLE_LEN * 4);
        assert_eq!(
            crate::util::fnv::fnv1a64_fold_bytes(crate::util::fnv::FNV1A64_OFFSET_BASIS, bytes),
            RETAIL_FNV1A64
        );
        let table = TrigTable::embedded();
        assert_eq!(table.entries.len(), TABLE_LEN);
        assert!(
            table
                .entries
                .iter()
                .zip(bytes.as_chunks::<4>().0)
                .all(|(entry, raw)| entry.to_bits() == u32::from_le_bytes(*raw)),
            "decoding changed a checked table entry"
        );
    }

    #[test]
    fn the_computed_acos_table_is_the_retail_table() {
        let acos = AcosTable::retail();
        assert_eq!(acos.entries.len(), ACOS_TABLE_LEN);
        assert_eq!(acos.fnv1a64(), ACOS_RETAIL_FNV1A64);

        assert_eq!(acos.entry(0).to_bits(), 0xbfc9_0fda);
        assert_eq!(acos.entry(2048).to_bits(), 0);
        assert_eq!(acos.entry(4096).to_bits(), 0x3fc9_0fda);
    }

    #[test]
    fn the_retail_image_matches_the_checked_tables_byte_for_byte() {
        let Some(image) = retail_executable() else {
            eprintln!("skipped: set RA2_DIR to the retail install to run this");
            return;
        };
        let table_at = |va: u32, len: usize| {
            let offset = executable::file_offset_of(&image, va).expect("mapped table address");
            image[offset..offset + len].to_vec()
        };
        assert_eq!(
            table_at(TABLE_VA, TABLE_LEN * 4),
            crate::util::native_trig::RETAIL_SINE_TABLE.as_slice()
        );
        let computed: Vec<u8> = AcosTable::retail()
            .entries
            .iter()
            .flat_map(|entry| entry.to_le_bytes())
            .collect();
        assert_eq!(table_at(ACOS_TABLE_VA, ACOS_TABLE_LEN * 4), computed);
    }
}
