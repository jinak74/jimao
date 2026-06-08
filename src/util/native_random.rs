use crate::util::native_x87::NativeF64Bits;

pub(crate) const STATE_WORDS: usize = 250;

pub(crate) const RANDOM_RANGED_UNIT_SCALE: NativeF64Bits =
    NativeF64Bits::from_bits(0x3e00_0000_0040_0000);

const UNIT_SCALE_NUMERATOR: u128 = (1 << 30) + 1;
const UNIT_SCALE_EXPONENT: i32 = -61;

const UNIT_DRAW_COUNT: u32 = 0x7fff_ffff;

pub(crate) const fn unit_draw_threshold(band: f64) -> u32 {
    if band.is_nan() || band >= 1.0 {
        return UNIT_DRAW_COUNT;
    }
    if band <= 0.0 {
        return 0;
    }

    let bits = band.to_bits();
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1 << 52) - 1);
    let (mant, exp) = if exp_field == 0 {
        (frac, -1074)
    } else {
        ((1 << 52) | frac, exp_field - 1075)
    };

    let k = exp - UNIT_SCALE_EXPONENT;
    let threshold = if k >= 0 {

        ((mant as u128) << k).div_ceil(UNIT_SCALE_NUMERATOR)
    } else if k > -64 {

        (mant as u128).div_ceil(UNIT_SCALE_NUMERATOR << -k)
    } else {

        1
    };
    if threshold < UNIT_DRAW_COUNT as u128 {
        threshold as u32
    } else {
        UNIT_DRAW_COUNT
    }
}

pub(crate) fn minutes_timer_frames(minutes: NativeF64Bits, draw: u32) -> (i32, NativeF64Bits) {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    let minutes = X87::load_f64(minutes);
    let upper = X87::store_f64_masked_chop(X87::mul(minutes, X87::load_i32(1800)));
    let lower = X87::load_f64(X87::store_f64_masked_chop(X87::mul(
        minutes,
        X87::load_i32(450),
    )));
    let fraction = X87::mul(
        X87::load_i32(draw as i32),
        X87::load_f64(RANDOM_RANGED_UNIT_SCALE),
    );
    let duration = X87::ftol_i32_low_masked(X87::add(
        X87::mul(X87::sub(X87::load_f64(upper), lower), fraction),
        lower,
    ));
    (duration, upper)
}

pub(crate) const LAG: usize = 0x67;

const SEED_TABLE_1: [u32; 4] = [0xBAA9_6887, 0x1E17_D32C, 0x03BC_DC3C, 0x0F33_D1B2];

const SEED_TABLE_2: [u32; 4] = [0x4B0F_3B58, 0xE874_F0C3, 0x6955_C5A6, 0x55A7_CA46];

pub(crate) fn seeded_words(seed: u32) -> [u32; STATE_WORDS] {
    let mut words = [0; STATE_WORDS];
    for (index, word) in words.iter_mut().enumerate() {
        let mut previous = seed;
        let mut mixed = index as u32;
        for round in 0..SEED_TABLE_1.len() {
            let input = SEED_TABLE_1[round] ^ mixed;

            let high = (input as i32) >> 16;
            let low = input & 0xFFFF;
            let square_mix =
                (!high.wrapping_mul(high)).wrapping_add((low as i32).wrapping_mul(low as i32));
            let rotated = ((square_mix >> 16) as u32) | ((square_mix as u32) << 16);
            let cross = (high as u32).wrapping_mul(low);
            let next = (rotated ^ SEED_TABLE_2[round]).wrapping_add(cross) ^ previous;
            previous = mixed;
            mixed = next;
        }
        *word = mixed;
    }
    words
}

#[inline]
pub(crate) fn draw(words: &mut [u32], lead: &mut usize, lagged: &mut usize) -> u32 {
    let value = words[*lead] ^ words[*lagged];
    words[*lead] = value;
    *lead += 1;
    if *lead >= STATE_WORDS {
        *lead = 0;
    }
    *lagged += 1;
    if *lagged >= STATE_WORDS {
        *lagged = 0;
    }
    value
}
