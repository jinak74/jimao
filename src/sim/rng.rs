use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::util::sync::Mutex;

use crate::rng_continuation::MapGenRngContinuation;
use crate::util::native_random;

pub(crate) fn abs_before_modulo(draw: u32, divisor: i32) -> i32 {
    if divisor == 0 {
        return 0;
    }
    (draw as i32).wrapping_abs().wrapping_rem(divisor)
}

const RNG_TABLE_LEN: usize = native_random::STATE_WORDS;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static DRAW_TRACE: std::cell::RefCell<Option<Vec<serde_json::Value>>> = const { std::cell::RefCell::new(None) };
    static DRAW_LOGIC_OBJECT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) struct DrawLogicObject(Option<u64>);

#[cfg(any(test, feature = "test-support"))]
impl Drop for DrawLogicObject {
    fn drop(&mut self) {
        DRAW_LOGIC_OBJECT.set(self.0);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn observe_logic_object(id: u64) -> DrawLogicObject {
    DrawLogicObject(DRAW_LOGIC_OBJECT.replace(Some(id)))
}

#[cfg(any(test, feature = "test-support"))]
pub fn trace_draws<T>(run: impl FnOnce() -> T) -> (T, Vec<serde_json::Value>) {
    DRAW_TRACE.with_borrow_mut(|trace| {
        assert!(trace.is_none(), "nested RNG traces");
        *trace = Some(Vec::new());
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            DRAW_TRACE.with_borrow_mut(|trace| *trace = None);
        }
    }
    let reset = Reset;
    let result = run();
    let trace = DRAW_TRACE.with_borrow_mut(|trace| trace.take().unwrap());
    drop(reset);
    (result, trace)
}

#[cfg(any(test, feature = "test-support"))]
pub fn traced_draw_count() -> Option<usize> {
    DRAW_TRACE.with_borrow(|trace| trace.as_ref().map(Vec::len))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) struct UntracedDraws(Option<Vec<serde_json::Value>>);

#[cfg(any(test, feature = "test-support"))]
impl Drop for UntracedDraws {
    fn drop(&mut self) {
        DRAW_TRACE.set(self.0.take());
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn untraced_draws() -> UntracedDraws {
    UntracedDraws(DRAW_TRACE.take())
}

#[cfg(any(test, feature = "test-support"))]
fn portable_callers(callers: String) -> String {
    let separator = std::path::MAIN_SEPARATOR;
    let root = crate::test_fixture::checkout_root();
    let mut callers = callers;

    if let Ok(cwd) = std::env::current_dir()
        && let (Ok(cwd), Ok(canonical_root)) = (cwd.canonicalize(), root.canonicalize())
        && let Ok(below) = cwd.strip_prefix(&canonical_root)
        && !below.as_os_str().is_empty()
    {
        callers = callers.replace(
            &format!("at .{separator}"),
            &format!("at .{separator}{}{separator}", below.display()),
        );
    }
    let checkout = format!("{}{separator}", root.display());
    let mut callers = callers.replace(&checkout, "");
    for home in ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
    {
        let home = home.trim_end_matches(['/', '\\']);
        if !home.is_empty() {
            callers = callers.replace(&format!("{home}{separator}"), &format!("~{separator}"));
        }
    }
    callers
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SimRng {
    disabled: u8,
    index_a: i32,
    index_b: i32,

    #[serde(with = "table")]
    state: [u32; RNG_TABLE_LEN],

    #[serde(skip)]
    turns: TurnStreams,
}

#[derive(Debug, Clone, Copy, Default)]
struct TurnStreams {

    key: Option<u64>,

    turn: Option<TurnStream>,
}

#[derive(Debug, Clone, Copy)]
struct TurnStream {

    object: u64,
    state: u64,

    #[cfg(debug_assertions)]
    table_at_entry: u64,
}

impl TurnStream {
    const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

    #[inline]
    fn draw(&mut self) -> u32 {
        self.state = self.state.wrapping_add(Self::GAMMA);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 32) as u32
    }
}

mod table {
    use super::RNG_TABLE_LEN;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        words: &[u32; RNG_TABLE_LEN],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(words)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[u32; RNG_TABLE_LEN], D::Error> {
        let words = Vec::<u32>::deserialize(deserializer)?;

        if crate::util::save_codec::layout::describing() {
            return Ok([0; RNG_TABLE_LEN]);
        }
        words.try_into().map_err(|words: Vec<u32>| {
            serde::de::Error::custom(format!(
                "the random number table holds {} words, not {RNG_TABLE_LEN}",
                words.len()
            ))
        })
    }
}

#[derive(Debug, Clone)]
pub struct MainRng {
    state: Arc<Mutex<SimRng>>,
}

impl MainRng {
    pub fn new(seed: u64) -> Self {
        SimRng::new(seed).into()
    }

    pub fn draws(&self) -> MainRngDraws {
        MainRngDraws {
            state: Arc::clone(&self.state),
        }
    }

    pub(super) fn install(&self, cursor: SimRng) {
        *self.state.lock().expect("Main RNG poisoned") = cursor;
    }

    pub fn next_u32(&self) -> u32 {
        self.state.lock().expect("Main RNG poisoned").next_u32()
    }

    pub fn logical_state(&self) -> SimRngLogicalState {
        self.state
            .lock()
            .expect("Main RNG poisoned")
            .logical_state()
    }

    pub fn checkpoint(&self) -> SimRng {
        self.state.lock().expect("Main RNG poisoned").clone()
    }

    pub fn state(&self) -> u64 {
        self.state.lock().expect("Main RNG poisoned").state()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn native_state_hex(&self) -> String {
        self.logical_state().native_state_hex()
    }
}

impl From<SimRng> for MainRng {
    fn from(state: SimRng) -> Self {
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }
}

#[derive(Clone)]
pub struct MainRngDraws {
    state: Arc<Mutex<SimRng>>,
}

impl MainRngDraws {
    pub fn next_u32(&self) -> u32 {
        self.state.lock().expect("Main RNG poisoned").next_u32()
    }

    pub fn ranged(&self, low: i32, high: i32) -> i32 {
        self.state
            .lock()
            .expect("Main RNG poisoned")
            .next_range_i32_inclusive(low, high)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimRngLogicalView<'a> {
    pub disabled: u8,
    pub index_a: i32,
    pub index_b: i32,
    pub words: &'a [u32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimRngLogicalState {
    pub disabled: u8,
    pub index_a: i32,
    pub index_b: i32,
    pub words: [u32; RNG_TABLE_LEN],
}

#[cfg(any(test, feature = "test-support"))]
impl SimRngLogicalState {

    pub fn native_state_hex(&self) -> String {
        let mut bytes = Vec::with_capacity(0x3f4);
        bytes.extend_from_slice(&u32::from(self.disabled).to_le_bytes());
        bytes.extend_from_slice(&self.index_a.to_le_bytes());
        bytes.extend_from_slice(&self.index_b.to_le_bytes());
        for word in &self.words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl SimRng {

    pub fn valid_checkpoint(&self) -> bool {
        (0..RNG_TABLE_LEN as i32).contains(&self.index_a)
            && (0..RNG_TABLE_LEN as i32).contains(&self.index_b)
    }

    pub fn new(seed: u64) -> Self {
        Self {
            disabled: 0,
            index_a: 0,
            index_b: native_random::LAG as i32,
            state: native_random::seeded_words(seed as u32),
            turns: TurnStreams::default(),
        }
    }

    pub fn from_mapgen_continuation(continuation: MapGenRngContinuation) -> Self {
        let (disabled, words, index_a, index_b) = continuation.into_native_parts();
        Self {
            disabled,
            index_a: i32::try_from(index_a).expect("MapGen cursor A fits native i32"),
            index_b: i32::try_from(index_b).expect("MapGen cursor B fits native i32"),
            state: words,
            turns: TurnStreams::default(),
        }
    }

    pub(super) fn mapgen_continuation(&self) -> MapGenRngContinuation {
        let state = self.logical_state();
        MapGenRngContinuation::from_native_parts(
            state.disabled,
            state.words,
            usize::try_from(state.index_a).expect("MapGen cursor A is non-negative"),
            usize::try_from(state.index_b).expect("MapGen cursor B is non-negative"),
        )
    }

    pub fn state(&self) -> u64 {
        let table = self.table_state();
        match self.turns.turn {
            Some(turn) => crate::util::fnv::fnv1a64_fold_bytes(table, &turn.state.to_le_bytes()),
            None => table,
        }
    }

    fn table_state(&self) -> u64 {
        let mut hash = crate::util::fnv::FNV1A64_OFFSET_BASIS;
        let mut mix = |value: u64| {
            hash = crate::util::fnv::fnv1a64_fold_bytes(hash, &value.to_le_bytes());
        };
        mix(u64::from(self.disabled));
        mix(self.index_a as u32 as u64);
        mix(self.index_b as u32 as u64);
        for &word in &self.state {
            mix(u64::from(word));
        }
        hash
    }

    pub fn equal_but_for_turn(&self, other: &SimRng) -> bool {
        self.disabled == other.disabled
            && self.index_a == other.index_a
            && self.index_b == other.index_b
            && self.state == other.state
            && self.turns.key == other.turns.key
    }

    pub(crate) fn begin_turn_streams(&mut self, frame: u32) {
        debug_assert!(self.turns.turn.is_none(), "a pass began inside a turn");
        let word = self.next_u32();
        self.turns.key = Some((u64::from(frame) << 32) | u64::from(word));
    }

    pub(crate) fn end_turn_streams(&mut self) {
        self.turns = TurnStreams::default();
    }

    pub(crate) fn enter_turn(&mut self, object: u64) {
        let Some(key) = self.turns.key else {
            return;
        };
        self.turns.turn = Some(TurnStream {
            object,
            state: key ^ object,
            #[cfg(debug_assertions)]
            table_at_entry: self.table_state(),
        });
    }

    pub(crate) fn leave_turn(&mut self, object: u64) {
        let turn = self.turns.turn.take();
        #[cfg(debug_assertions)]
        if self.turns.key.is_some() {
            let turn = turn.unwrap_or_else(|| {
                panic!("object {object}'s turn replaced the Scenario stream's turn part")
            });
            assert_eq!(
                turn.object, object,
                "object {object}'s slot ended in object {}'s turn",
                turn.object
            );
            assert_eq!(
                self.table_state(),
                turn.table_at_entry,
                "object {object}'s turn changed the Scenario table or its cursors"
            );
        }
        let _ = (turn, object);
    }

    pub(crate) fn has_turn_key(&self) -> bool {
        self.turns.key.is_some()
    }

    pub fn logical_view(&self) -> SimRngLogicalView<'_> {
        SimRngLogicalView {
            disabled: self.disabled,
            index_a: self.index_a,
            index_b: self.index_b,
            words: &self.state,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn native_state_hex(&self) -> String {
        self.logical_state().native_state_hex()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_native_state_hex_for_test(hex: &str) -> Self {
        assert_eq!(hex.len(), 0x3f4 * 2, "native Random object byte count");
        let bytes: Vec<u8> = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(&bytes[1..4], &[0, 0, 0], "unmodeled native padding");
        let word =
            |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        Self {
            disabled: bytes[0],
            index_a: word(4) as i32,
            index_b: word(8) as i32,
            state: std::array::from_fn(|i| word(12 + i * 4)),
            turns: TurnStreams::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_next_draws_for_test(draws: &[u32]) -> Self {
        assert!(draws.len() <= 125, "the lagged words must stay zero");
        let mut state = [0; RNG_TABLE_LEN];
        state[..draws.len()].copy_from_slice(draws);
        Self {
            disabled: 0,
            index_a: 0,
            index_b: 125,
            state,
            turns: TurnStreams::default(),
        }
    }

    pub fn logical_state(&self) -> SimRngLogicalState {
        SimRngLogicalState {
            disabled: self.disabled,
            index_a: self.index_a,
            index_b: self.index_b,
            words: self.state,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn answering(low: i32, high: i32, value: i32) -> Self {
        (0..)
            .map(Self::new)
            .find(|rng| rng.clone().next_range_i32_inclusive(low, high) == value)
            .expect("some seed answers every in-range value")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn index_b(&self) -> i32 {
        self.index_b
    }

    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        self.disabled.hash(hasher);
        self.index_a.hash(hasher);
        self.index_b.hash(hasher);
        self.state.hash(hasher);

        if let Some(turn) = &self.turns.turn {
            turn.state.hash(hasher);
        }
    }

    #[cfg(test)]
    pub fn next_u64(&mut self) -> u64 {
        let lo = u64::from(self.next_u32());
        let hi = u64::from(self.next_u32());
        lo | (hi << 32)
    }

    pub fn next_u32(&mut self) -> u32 {
        if self.disabled != 0 {
            return 0;
        }

        if let Some(turn) = self.turns.turn.as_mut() {
            let value = turn.draw();
            #[cfg(any(test, feature = "test-support"))]
            DRAW_TRACE.with_borrow_mut(|trace| {
                if let Some(trace) = trace {
                    let callers = std::backtrace::Backtrace::force_capture().to_string();
                    trace.push(serde_json::json!({
                        "stream": "turn", "turn_object": turn.object, "value": value,
                        "logic_object": DRAW_LOGIC_OBJECT.get(),
                        "callers": portable_callers(callers),
                    }));
                }
            });
            return value;
        }

        let a = self.index_a as usize;
        let b = self.index_b as usize;
        let (mut lead, mut lagged) = (a, b);
        let value = native_random::draw(&mut self.state, &mut lead, &mut lagged);
        self.index_a = lead as i32;
        self.index_b = lagged as i32;

        #[cfg(any(test, feature = "test-support"))]
        DRAW_TRACE.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                let callers = std::backtrace::Backtrace::force_capture().to_string();
                trace.push(serde_json::json!({
                    "stream": "table", "before_indices": [a, b], "value": value,
                    "logic_object": DRAW_LOGIC_OBJECT.get(),
                    "callers": portable_callers(callers),
                }));
            }
        });

        value
    }

    pub fn next_range_u32(&mut self, max_exclusive: u32) -> u32 {
        if max_exclusive == 0 {
            return 0;
        }
        self.next_range_u32_inclusive(0, max_exclusive - 1)
    }

    pub(crate) fn next_high_two_bits(&mut self) -> u8 {
        (self.next_u32() >> 30) as u8
    }

    pub fn next_range_i32_inclusive(&mut self, low: i32, high: i32) -> i32 {
        let (lo, hi) = if low <= high {
            (low, high)
        } else {
            (high, low)
        };
        if lo == hi {
            return lo;
        }
        let span = hi.wrapping_sub(lo) as u32;
        if span >= 0x7FFF_FFFF {
            return lo.wrapping_add(i32::MIN);
        }
        let mask = u32::MAX >> span.leading_zeros();
        loop {
            let sample = self.next_u32() & mask;
            if sample <= span {
                return lo.wrapping_add(sample as i32);
            }
        }
    }

    pub fn next_range_u32_inclusive(&mut self, low: u32, high: u32) -> u32 {
        let (lo, hi) = if low <= high {
            (low, high)
        } else {
            (high, low)
        };
        if lo == hi {
            return lo;
        }

        let span = hi.wrapping_sub(lo);
        if span >= 0x7FFF_FFFF {
            return lo.wrapping_add(0x8000_0000);
        }

        let mask = u32::MAX >> span.leading_zeros();
        loop {
            let sample = self.next_u32() & mask;
            if sample <= span {
                return lo.wrapping_add(sample);
            }
        }
    }

    pub fn next_raw_abs_modulo(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        (self.next_u32() as i32)
            .wrapping_rem(n as i32)
            .unsigned_abs()
    }

    pub fn next_raw_modulo_signed(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        (self.next_u32() as i32).wrapping_rem(n as i32)
    }

    pub fn random_double(&mut self) -> f64 {
        f64::from(self.next_range_i32_inclusive(1, i32::MAX)) / 2_147_483_648.0
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::{MainRng, SimRng, trace_draws};

    #[test]
    fn traced_draw_callers_name_no_checkout_or_home_path() {
        let (_, draws) = trace_draws(|| SimRng::new(1).next_u32());
        let callers = draws[0]["callers"].as_str().unwrap();
        assert!(
            callers.contains("next_u32"),
            "the trace keeps the call stack"
        );
        assert!(!callers.contains(&*crate::test_fixture::checkout_root().to_string_lossy()));

        assert!(
            !cfg!(unix) || callers.contains("at ./src/sim/rng.rs:"),
            "frames name their file from the checkout root: {callers}"
        );
        for home in ["HOME", "USERPROFILE"]
            .into_iter()
            .filter_map(|key| std::env::var(key).ok())
        {
            let home = home.trim_end_matches(['/', '\\']);
            let prefix = format!("{home}{}", std::path::MAIN_SEPARATOR);
            assert!(home.is_empty() || !callers.contains(&prefix));
        }
    }

    #[test]
    fn retained_mapgen_transport_preserves_all_logical_fields() {
        for disabled in [0, 7] {
            let mut resident = SimRng::new(0xC041_52FC);
            for _ in 0..353 {
                let _ = resident.next_u32();
            }
            resident.disabled = disabled;
            let before = resident.logical_state();
            let mut resumed = SimRng::from_mapgen_continuation(resident.mapgen_continuation());

            assert_eq!(resumed.logical_state(), before);
            assert_eq!(resident.logical_state(), before, "snapshot cannot draw");
            assert_eq!(resumed.next_u32(), resident.next_u32());
            assert_eq!(resumed.logical_state(), resident.logical_state());
        }
    }

    #[test]
    fn cloned_main_capabilities_interleave_callback_and_owner_draws() {
        let owner = MainRng::new(1);
        let local = owner.draws();
        let callback = local.clone();
        let (requests, pending) = std::sync::mpsc::sync_channel::<()>(0);
        let (answers, completed) = std::sync::mpsc::sync_channel(0);
        let worker = std::thread::spawn(move || {
            while pending.recv().is_ok() {
                answers
                    .send((callback.next_u32(), callback.ranged(0, 4)))
                    .unwrap();
            }
        });
        let mut reference = SimRng::new(1);
        for _ in 0..32 {
            let frozen = owner.logical_state();
            let before = reference.logical_state();
            assert_eq!(owner.next_u32(), reference.next_u32());
            requests.send(()).unwrap();
            let (raw, ranged) = completed.recv().unwrap();
            assert_eq!(raw, reference.next_u32());
            assert_eq!(ranged, reference.next_range_i32_inclusive(0, 4));
            assert_eq!(local.next_u32(), reference.next_u32());
            assert_eq!(owner.logical_state(), reference.logical_state());
            assert_eq!(
                frozen, before,
                "owned evidence survives later callback draws"
            );
        }
        drop(requests);
        worker.join().unwrap();
    }

    #[test]
    fn seed_zero_logical_state_matches_native_fixture_edges() {
        let state = SimRng::new(0).logical_state();
        assert_eq!(
            &state.words[..4],
            &[0xAD2E_AA18, 0x6670_51BB, 0xBEB8_385D, 0x1293_A6D6]
        );
        assert_eq!(
            &state.words[246..],
            &[0x62FD_BE0F, 0x2034_06B3, 0xAD5E_A053, 0xD72E_1536]
        );
    }

    #[test]
    fn test_inclusive_range_degenerate() {
        let mut rng = SimRng::new(1);
        let before = rng.state();
        assert_eq!(rng.next_range_u32_inclusive(7, 7), 7);
        assert_eq!(rng.state(), before);

        let before = rng.state();
        let value = rng.next_range_u32_inclusive(7, 3);
        assert!((3..=7).contains(&value));
        assert_ne!(rng.state(), before);
    }

    #[test]
    fn test_exclusive_single_choice_consumes_no_draw() {
        let mut rng = SimRng::new(99);
        let before = rng.state();
        assert_eq!(rng.next_range_u32(1), 0);
        assert_eq!(rng.state(), before);
    }

    #[test]
    fn test_gamemd_raw_sequence_seed_one() {
        let mut rng = SimRng::new(1);
        assert_eq!(rng.next_u32(), 0x78B7_6ED5);
        assert_eq!(rng.next_u32(), 0x275D_74AE);
        assert_eq!(rng.next_u32(), 0xDA63_B931);
    }

    #[test]
    fn next_raw_abs_modulo_seed_one_golden_and_single_draw() {

        let mut rng = SimRng::new(1);
        assert_eq!(rng.next_raw_abs_modulo(80), 21);
        assert_eq!(rng.next_raw_abs_modulo(80), 62);
        assert_eq!(rng.next_raw_abs_modulo(80), 15);

        let mut a = SimRng::new(1);
        a.next_raw_abs_modulo(80);
        let mut reference = SimRng::new(1);
        reference.next_u32();
        assert_eq!(a.state(), reference.state());
    }

    #[test]
    fn next_raw_modulo_signed_seed_one_golden_keeps_sign() {

        let mut rng = SimRng::new(1);
        assert_eq!(rng.next_raw_modulo_signed(10), 1);
        assert_eq!(rng.next_raw_modulo_signed(10), 2);
        assert_eq!(rng.next_raw_modulo_signed(10), -5);

        let mut a = SimRng::new(1);
        a.next_raw_modulo_signed(10);
        let mut reference = SimRng::new(1);
        reference.next_u32();
        assert_eq!(a.state(), reference.state());
    }

    #[test]
    fn raw_modulo_of_min_by_minus_one_is_zero() {
        for signed in [false, true] {
            let mut rng = SimRng::new(1);
            let (a, b) = (rng.index_a as usize, rng.index_b as usize);
            rng.state[a] = rng.state[b] ^ 0x8000_0000;
            let mut twin = rng.clone();
            if signed {
                assert_eq!(rng.next_raw_modulo_signed(u32::MAX), 0);
            } else {
                assert_eq!(rng.next_raw_abs_modulo(u32::MAX), 0);
            }
            assert_eq!(twin.next_u32(), 0x8000_0000);
            assert_eq!(rng.state(), twin.state());
        }
    }

    #[test]
    fn raw_modulo_zero_n_returns_zero_and_consumes_no_draw() {

        let mut rng = SimRng::new(1);
        let before = rng.state();
        assert_eq!(rng.next_raw_abs_modulo(0), 0);
        assert_eq!(rng.next_raw_modulo_signed(0), 0);
        assert_eq!(rng.state(), before);
    }

    #[test]
    fn signed_random_ranged_matches_unsigned_form_and_swaps_negative_bounds() {
        let mut signed = SimRng::new(0x5EED_0001);
        let mut unsigned = SimRng::new(0x5EED_0001);
        for _ in 0..64 {
            assert_eq!(
                signed.next_range_i32_inclusive(0, 29) as u32,
                unsigned.next_range_u32_inclusive(0, 29)
            );
        }
        assert_eq!(signed.state(), unsigned.state());

        let mut swapped = SimRng::new(0x5EED_0002);
        let mut reference = SimRng::new(0x5EED_0002);
        let value = swapped.next_range_i32_inclusive(0, -1);
        let expected = -1 + (reference.next_u32() & 1) as i32;
        assert_eq!(value, expected);
        assert_eq!(swapped.state(), reference.state());

        let mut equal = SimRng::new(0x5EED_0003);
        let before = equal.state();
        assert_eq!(equal.next_range_i32_inclusive(0, 0), 0);
        assert_eq!(equal.state(), before);
    }

    #[test]
    fn random_ranged_power_of_two_span_matches_gamemd_draw_stream() {

        let mut rng = SimRng::new(1);
        let v = rng.next_range_u32_inclusive(0, 4);
        assert_eq!(
            v, 1,
            "RandomRanged(0,4) on seed 1 must reject 5,6 then accept 1"
        );

        let mut reference = SimRng::new(1);
        for _ in 0..3 {
            reference.next_u32();
        }
        assert_eq!(
            rng.state(),
            reference.state(),
            "RandomRanged(0,4) must consume exactly 3 raw draws (rejection sampling)"
        );
    }

    #[test]
    fn random_double_consumes_one_inclusive_range_draw() {
        let mut doubled = SimRng::new(0x5EED);
        let mut ranged = SimRng::new(0x5EED);
        let value = doubled.random_double();
        let raw = ranged.next_range_i32_inclusive(1, i32::MAX);
        assert_eq!(value, f64::from(raw) / 2_147_483_648.0);
        assert!((0.0..1.0).contains(&value), "{value}");
        assert_eq!(
            doubled.native_state_hex(),
            ranged.native_state_hex(),
            "same cursor advance"
        );
    }

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename = "SimRng")]
    struct VecTableRng {
        disabled: u8,
        index_a: i32,
        index_b: i32,
        state: Vec<u32>,
    }

    #[test]
    fn the_inline_table_keeps_the_vec_bytes_layout_and_hash() {
        use crate::util::save_codec;
        use std::hash::Hasher;

        let mut rng = SimRng::new(0x5EED);
        for _ in 0..77 {
            rng.next_u32();
        }
        let old = VecTableRng {
            disabled: rng.disabled,
            index_a: rng.index_a,
            index_b: rng.index_b,
            state: rng.state.to_vec(),
        };
        let old_bytes = save_codec::serialize(&old).unwrap();
        assert_eq!(save_codec::serialize(&rng).unwrap(), old_bytes);
        let loaded: SimRng = save_codec::deserialize(&old_bytes).unwrap();
        assert_eq!(loaded.logical_state(), rng.logical_state());
        assert_eq!(
            save_codec::layout::describe::<SimRng>().unwrap(),
            save_codec::layout::describe::<VecTableRng>().unwrap()
        );

        let mut new_hash = std::collections::hash_map::DefaultHasher::new();
        rng.hash_state(&mut new_hash);
        let mut old_hash = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&old.disabled, &mut old_hash);
        std::hash::Hash::hash(&old.index_a, &mut old_hash);
        std::hash::Hash::hash(&old.index_b, &mut old_hash);
        std::hash::Hash::hash(&old.state, &mut old_hash);
        assert_eq!(new_hash.finish(), old_hash.finish());
    }

    #[test]
    fn a_table_of_another_length_is_refused_when_read() {
        let short = VecTableRng {
            disabled: 0,
            index_a: 0,
            index_b: 0,
            state: vec![1; 249],
        };
        let bytes = crate::util::save_codec::serialize(&short).unwrap();
        let error = crate::util::save_codec::deserialize::<SimRng>(&bytes)
            .unwrap_err()
            .to_string();
        assert!(error.contains("holds 249 words, not 250"), "{error}");
    }

    const TURN_42: [u32; 4] = [0x06bb_4e99, 0x418a_7724, 0x2ebb_1fb7, 0x680b_647a];
    const TURN_43: [u32; 4] = [0xd00a_e455, 0xbba2_2da9, 0xf625_cf44, 0x91a8_58a7];

    #[test]
    fn a_turn_draws_its_own_stream_from_the_pass_key_and_its_object() {
        let turn = |rng: &mut SimRng, object| {
            rng.enter_turn(object);
            let words: Vec<u32> = (0..4).map(|_| rng.next_u32()).collect();
            rng.leave_turn(object);
            words
        };
        let mut rng = SimRng::with_next_draws_for_test(&[0x1234_5678, 0xAAAA_0001, 0xAAAA_0002]);
        rng.begin_turn_streams(7);
        assert_eq!(turn(&mut rng, 42), TURN_42);
        assert_eq!(turn(&mut rng, 43), TURN_43);
        assert_eq!(turn(&mut rng, 42), TURN_42);
        assert_eq!(rng.next_u32(), 0xAAAA_0001, "a draw outside a turn");
        rng.end_turn_streams();
        assert_eq!(rng.next_u32(), 0xAAAA_0002);

        let mut other = SimRng::with_next_draws_for_test(&[5, 6, 0x1234_5678]);
        let _ = (other.next_u32(), other.next_u32());
        other.begin_turn_streams(7);
        assert_eq!(turn(&mut other, 43), TURN_43);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "object 42's turn replaced the Scenario stream's turn part")]
    fn a_copy_made_in_a_turn_keeps_its_draws_only_when_written_back() {
        let mut rng = SimRng::with_next_draws_for_test(&[0x1234_5678, 1]);
        rng.begin_turn_streams(7);
        let mut before_the_turn = rng.clone();
        rng.enter_turn(42);
        {
            let mut dropped = rng.clone();
            assert_eq!(dropped.next_u32(), TURN_42[0]);
        }
        let mut kept = rng.clone();
        assert_eq!(kept.next_u32(), TURN_42[0]);
        assert!(kept.equal_but_for_turn(&rng));
        assert_ne!(
            kept.state(),
            rng.state(),
            "the state names the turn's draws"
        );
        rng = kept;
        assert_eq!(rng.next_u32(), TURN_42[1]);
        rng.leave_turn(42);

        rng.enter_turn(42);
        let _ = before_the_turn.next_u32();
        rng = before_the_turn;
        rng.leave_turn(42);
    }
}
