use super::rng::RmgRng;
use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering, X87Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TruncF64(X87Value);

impl TruncF64 {
    pub fn zero() -> Self {
        Self(X87Chop53::load_i32(0))
    }

    pub fn is_zero(self) -> bool {
        X87Chop53::compare(self.0, X87Chop53::load_i32(0)) == X87Ordering::Equal
    }

    pub fn from_f64(value: f64) -> Self {
        X87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits()))
            .map_or_else(|_| Self::zero(), Self)
    }

    pub fn to_f64(self) -> f64 {
        let bits = X87Chop53::store_f64(self.0).expect("generator values stay inside binary64");
        f64::from_bits(bits.bits())
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "named calls keep the FPU operation sequence explicit at ~200 call sites"
    )]
    pub fn neg(self) -> Self {
        Self(X87Chop53::neg(self.0))
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "named calls keep the FPU operation sequence explicit at ~200 call sites"
    )]
    pub fn mul(self, rhs: Self) -> Self {
        Self(X87Chop53::mul(self.0, rhs.0))
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "named calls keep the FPU operation sequence explicit at ~200 call sites"
    )]
    pub fn div(self, rhs: Self) -> Self {
        X87Chop53::div(self.0, rhs.0).map_or_else(|_| Self::zero(), Self)
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "named calls keep the FPU operation sequence explicit at ~200 call sites"
    )]
    pub fn add(self, rhs: Self) -> Self {
        Self(X87Chop53::add(self.0, rhs.0))
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "named calls keep the FPU operation sequence explicit at ~200 call sites"
    )]
    pub fn sub(self, rhs: Self) -> Self {
        Self(X87Chop53::sub(self.0, rhs.0))
    }

    pub fn abs(self) -> Self {
        if self.lt(Self::zero()) {
            self.neg()
        } else {
            self
        }
    }

    pub fn lt(self, rhs: Self) -> bool {
        X87Chop53::compare(self.0, rhs.0) == X87Ordering::Less
    }
}

impl From<X87Value> for TruncF64 {
    fn from(value: X87Value) -> Self {
        Self(value)
    }
}

impl From<TruncF64> for X87Value {
    fn from(value: TruncF64) -> Self {
        value.0
    }
}

impl From<TruncF64> for crate::util::native_x87::MaskedX87Value {
    fn from(value: TruncF64) -> Self {
        value.0.into()
    }
}

pub fn narrow_to_f32(value: TruncF64) -> TruncF64 {
    TruncF64::from_f64(f64::from(f32::from_bits(narrow_to_f32_bits(value))))
}

fn narrow_to_f32_bits(value: TruncF64) -> u32 {
    X87Chop53::store_f32_masked_chop(value.0).bits()
}

pub fn approx_sqrt(value: TruncF64) -> TruncF64 {
    if value.is_zero() {
        return TruncF64::zero();
    }
    let result_bits = crate::util::native_x87::sqrt_approx_bits(narrow_to_f32_bits(value));
    TruncF64::from_f64(f64::from(f32::from_bits(result_bits)))
}

pub fn store_f32(value: TruncF64) -> f32 {
    f32::from_bits(narrow_to_f32_bits(value))
}

pub fn jittered_distance_key(squared_distance: i32, draw: u32) -> f32 {
    let jitter = TruncF64::from_f64(f64::from(draw))
        .mul(TruncF64::from_f64(5.0))
        .mul(TruncF64::from_f64(f64::from_bits(super::rng::RANGE_K_BITS)));
    store_f32(approx_sqrt(TruncF64::from_f64(f64::from(squared_distance))).add(jitter))
}

pub fn approx_sqrt_f32(squared_distance: i32) -> f32 {
    approx_sqrt(TruncF64::from_f64(f64::from(squared_distance))).to_f64() as f32
}

pub fn ln(value: TruncF64) -> TruncF64 {
    TruncF64::from_f64(libm::log(value.to_f64()))
}

#[derive(Debug, Default, Clone)]
pub struct Gaussian {
    cached: Option<TruncF64>,
}

impl Gaussian {

    pub fn next(&mut self, rng: &mut RmgRng) -> f64 {
        self.next_trunc(rng).to_f64()
    }

    fn next_trunc(&mut self, rng: &mut RmgRng) -> TruncF64 {
        if let Some(cached) = self.cached.take() {
            return cached;
        }

        let one = TruncF64::from_f64(1.0);
        let (x, y, r2) = loop {
            let x = unit_to_signed(rng, one);
            let y = unit_to_signed(rng, one);

            let r2 = y.mul(y).add(x.mul(x));

            if r2.lt(one) && !r2.is_zero() {
                break (x, y, r2);
            }
        };

        let log = ln(r2);

        let scaled = log.neg().sub(log).div(r2);
        let scale = approx_sqrt(scaled);

        self.cached = Some(scale.mul(y));
        scale.mul(x)
    }
}

fn unit_to_signed(rng: &mut RmgRng, one: TruncF64) -> TruncF64 {
    let unit = TruncF64::from_f64(rng.next_unit());
    unit.add(unit).sub(one)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    const RETAIL_SQRT_SPOT: &[(u32, u32)] = &[
        (0, 0x0000_0000),
        (1, 0x0000_01FF),
        (2, 0x0000_03FF),
        (7, 0x0000_0DFF),
        (100, 0x0000_C764),
        (4096, 0x001C_C470),
        (8191, 0x0035_0389),
        (8192, 0x0035_04F3),
        (8193, 0x0035_07C7),
        (12000, 0x005B_16CA),
        (16383, 0x007F_FDFF),
    ];

    #[test]
    fn jittered_key_store_truncates() {
        let key = jittered_distance_key(0, u32::MAX);
        assert_eq!(key, f32::from_bits(5.0f32.to_bits() - 1));
    }
    #[test]
    fn sqrt_table_matches_retail_at_the_pinned_points() {
        for &(index, retail) in RETAIL_SQRT_SPOT {
            assert_eq!(
                crate::util::native_x87::sqrt_approx_table_entry(index),
                retail,
                "sqrt table entry {index}"
            );
        }
    }

    #[test]
    fn approx_sqrt_f32_is_close_but_not_a_real_root() {
        assert_eq!(approx_sqrt_f32(0), 0.0);
        assert_eq!(approx_sqrt_f32(1), 1.0, "entry 0 is exact");
        assert!((f64::from(approx_sqrt_f32(100)) - 10.0).abs() < 1e-3);

        assert_ne!(approx_sqrt_f32(1_234_567), 1_234_567.0f32.sqrt());

        let mut previous = 0.0f32;
        for squared in 0..2000 {
            let value = approx_sqrt_f32(squared);
            assert!(value >= previous, "non-monotone at {squared}");
            previous = value;
        }
    }

    #[test]
    fn arithmetic_agrees_with_f64_when_results_are_exact() {

        let cases = [(3.0, 5.0), (0.5, 0.25), (-2.0, 8.0), (1.5, -0.75)];
        for (a, b) in cases {
            let (ta, tb) = (TruncF64::from_f64(a), TruncF64::from_f64(b));
            assert_eq!(ta.add(tb).to_f64(), a + b, "{a} + {b}");
            assert_eq!(ta.sub(tb).to_f64(), a - b, "{a} - {b}");
            assert_eq!(ta.mul(tb).to_f64(), a * b, "{a} * {b}");
            assert_eq!(ta.div(tb).to_f64(), a / b, "{a} / {b}");
        }
    }

    #[test]
    fn truncation_differs_from_rounding_where_it_should() {

        let third = TruncF64::from_f64(1.0).div(TruncF64::from_f64(3.0));
        let rounded = 1.0f64 / 3.0;
        assert!(
            third.to_f64() <= rounded,
            "truncation must never exceed the rounded value"
        );
        assert!((third.to_f64() - rounded).abs() <= f64::EPSILON);
    }

    #[test]
    fn approx_sqrt_is_less_accurate_than_f64_sqrt() {

        let value = TruncF64::from_f64(2.0);
        let approx = approx_sqrt(value).to_f64();
        let exact = 2.0f64.sqrt();
        assert_ne!(
            approx, exact,
            "an exact sqrt would produce different terrain"
        );
        assert!(
            (approx - exact).abs() < 1e-6,
            "on an exact table index it should still be close: {approx} vs {exact}"
        );
    }

    #[test]
    fn approx_sqrt_handles_both_exponent_parities() {

        const TABLE_QUANTISATION: f64 = 1.0 / 16384.0;
        for value in [1.0, 2.0, 4.0, 8.0, 0.5, 0.25, 100.0, 1e-6, 3.7, 1e6] {
            let approx = approx_sqrt(TruncF64::from_f64(value)).to_f64();
            let exact = value.sqrt();
            let relative = (approx - exact).abs() / exact;
            assert!(
                relative < TABLE_QUANTISATION,
                "sqrt({value}): {approx} vs {exact} (relative {relative})"
            );
            assert!(approx > 0.0, "sqrt({value}) must stay positive");
        }
    }

    #[test]
    fn ln_is_the_same_on_every_target() {

        assert_eq!(
            ln(TruncF64::from_f64(3.0)).to_f64().to_bits(),
            1.098_612_288_668_109_6_f64.to_bits()
        );
    }

    #[test]
    fn gaussian_cache_alternates_and_saves_draws() {
        let mut rng = RmgRng::new(1234);
        let mut gaussian = Gaussian::default();

        let mut probe = RmgRng::new(1234);
        let mut probe_gaussian = Gaussian::default();
        let _ = probe_gaussian.next(&mut probe);
        let mut after_first = probe.clone();
        let _ = probe_gaussian.next(&mut probe);
        let mut after_second = probe.clone();
        assert_eq!(
            after_first.next_u32(),
            after_second.next_u32(),
            "the cached call must not advance the stream"
        );

        let a = gaussian.next(&mut rng);
        let b = gaussian.next(&mut rng);
        assert!(a.is_finite() && b.is_finite());
    }
}
