use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering, X87Value, sqrt_approx_f32};
use crate::util::retail_trig::TrigTable;

pub const FRAME_WIDTH: usize = 512;

pub const FRAME_HEIGHT: usize = 256;

pub const FRAME_COUNT: usize = 80;

pub(crate) const RING_STEP: NativeF64Bits = NativeF64Bits::from_bits(0x401c_7333_3333_3334);

const F64_57: NativeF64Bits = NativeF64Bits::from_bits(0x404c_8000_0000_0000);
const F64_38: NativeF64Bits = NativeF64Bits::from_bits(0x4043_0000_0000_0000);
const F64_0_11: NativeF64Bits = NativeF64Bits::from_bits(0x3fbc_28f5_c28f_5c29);
const F64_3_5: NativeF64Bits = NativeF64Bits::from_bits(0x400c_0000_0000_0000);
const F64_3: NativeF64Bits = NativeF64Bits::from_bits(0x4008_0000_0000_0000);
const F64_51: NativeF64Bits = NativeF64Bits::from_bits(0x4049_8000_0000_0000);
const F64_256: NativeF64Bits = NativeF64Bits::from_bits(0x4070_0000_0000_0000);
const F64_1_2: NativeF64Bits = NativeF64Bits::from_bits(0x3ff3_3333_3333_3333);

pub struct RippleFrames {
    bytes: Vec<u8>,
}

impl RippleFrames {

    pub fn shared() -> &'static Self {
        static FRAMES: crate::util::sync::OnceLock<RippleFrames> =
            crate::util::sync::OnceLock::new();
        FRAMES.get_or_init(|| Self::generate(TrigTable::embedded()))
    }

    pub(crate) fn force_sample(&self, frame: i32, radius: i32) -> i8 {
        self.bytes[frame as usize * FRAME_WIDTH * FRAME_HEIGHT
            + FRAME_HEIGHT / 2 * FRAME_WIDTH
            + FRAME_WIDTH / 2
            + radius as usize] as i8
    }

    pub(crate) fn generate(trig: &TrigTable) -> Self {
        let f64 = |bits| X87Chop53::load_f64(bits).expect("finite constant");
        let step = f64(RING_STEP);

        let mut lo = X87Chop53::sub(f64(NativeF64Bits::POSITIVE_ZERO), f64(F64_57));
        let mut hi = f64(NativeF64Bits::POSITIVE_ZERO);

        let distances: Vec<X87Value> = (0..FRAME_HEIGHT as i32 / 2)
            .flat_map(|y| (0..FRAME_WIDTH as i32 / 2).map(move |x| x * x + y * y * 4))
            .map(|sum| {
                let root = sqrt_approx_f32(X87Chop53::load_i32(sum)).expect("finite sum");
                X87Chop53::load_f32(root).expect("Sqrt_Approx returns a finite value")
            })
            .collect();
        let mut bytes = vec![0xff; FRAME_COUNT * FRAME_WIDTH * FRAME_HEIGHT];
        for (n, frame) in bytes
            .as_chunks_mut::<{ FRAME_WIDTH * FRAME_HEIGHT }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let advance = X87Chop53::mul(X87Chop53::load_i32(n as i32), step);
            for y in (0..FRAME_HEIGHT / 2).rev() {
                for x in (0..FRAME_WIDTH / 2).rev() {
                    let d = distances[y * FRAME_WIDTH / 2 + x];
                    if X87Chop53::compare(d, lo) == X87Ordering::Less
                        || X87Chop53::compare(d, hi) == X87Ordering::Greater
                    {
                        continue;
                    }
                    let angle = X87Chop53::mul(
                        X87Chop53::add(X87Chop53::sub(d, advance), f64(F64_38)),
                        f64(F64_0_11),
                    );
                    let wave = X87Chop53::add(
                        X87Chop53::mul(trig.sin_from_table(angle), f64(F64_3_5)),
                        f64(F64_3),
                    );
                    let falloff = X87Chop53::add(
                        X87Chop53::div(d, f64(F64_51)).expect("nonzero divisor"),
                        f64(NativeF64Bits::ONE),
                    );
                    let height = X87Chop53::add(
                        X87Chop53::div(wave, falloff).expect("the falloff is at least 1"),
                        f64(NativeF64Bits::HALF),
                    );
                    let byte = spiral_index(0, X87Chop53::ftol_i32_low_masked(height)) as u8;
                    let (cx, cy) = (FRAME_WIDTH / 2, FRAME_HEIGHT / 2);
                    for (px, py) in [
                        (cx + x, cy + y),
                        (cx - x, cy + y),
                        (cx + x, cy - y),
                        (cx - x, cy - y),
                    ] {
                        frame[py * FRAME_WIDTH + px] = byte;
                    }
                }
            }

            let room = X87Chop53::sub(f64(F64_256), step);
            if X87Chop53::compare(room, hi) == X87Ordering::Greater {
                hi = X87Chop53::add(step, hi);
            }
            lo = X87Chop53::add(X87Chop53::mul(step, f64(F64_1_2)), lo);
            if X87Chop53::compare(lo, hi) == X87Ordering::Greater {
                lo = hi;
            }
        }
        Self { bytes }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn spiral_index(x: i32, y: i32) -> i32 {
    if x == 0 && y == 0 {
        return 0;
    }
    let m = x.wrapping_abs().max(y.wrapping_abs());
    let base = 1 + (1..m).map(|k| k * 8).sum::<i32>();
    if x == m {
        base + y + m
    } else if y == m {
        base + (m * 3 - x)
    } else if x == -m {
        base + (m * 5 - y)
    } else {
        base + m * 7 + x
    }
}

pub(crate) fn spiral_point(index: i32) -> (i32, i32) {
    let mut rest = index - 1;
    let mut ring = 1;
    if rest >= 8 {
        let mut length = 8;
        loop {
            rest -= length;
            length += 8;
            ring += 1;
            if rest < length {
                break;
            }
        }
    }
    if rest < ring * 2 + 1 {
        (ring, rest - ring)
    } else if rest < ring * 4 + 1 {
        (ring * 3 - rest, ring)
    } else if rest < ring * 6 + 1 {
        (-ring, ring * 5 - rest)
    } else {
        (rest - ring * 7, -ring)
    }
}

pub fn displacement(byte: u8) -> Option<[i32; 2]> {
    let index = i32::from(byte as i8);
    (index > 0).then(|| {
        let (x, y) = spiral_point(index);
        [x, y * 2]
    })
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "ion_blast_ripple_tests.rs"]
mod tests;
