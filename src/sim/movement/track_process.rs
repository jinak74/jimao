use super::drive_track::{self, TrackPoint, TurnTrack};
use crate::sim::components::DriveCoord;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

const POINT_COST: i32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TrackProgress {
    turn_index: i32,

    cursor: i32,
    reversed: bool,
    residual: i32,
}

impl TrackProgress {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn for_test(
        turn_index: i32,
        cursor: i32,
        reversed: bool,
        residual: i32,
    ) -> Self {
        Self {
            turn_index,
            cursor,
            reversed,
            residual,
        }
    }

    pub const fn turn_index(&self) -> i32 {
        self.turn_index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_turn_index(&mut self, turn_index: i32) {
        self.turn_index = turn_index;
    }

    pub const fn cursor(&self) -> i32 {
        self.cursor
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_cursor(&mut self, cursor: i32) {
        self.cursor = cursor;
    }

    pub(crate) const fn reversed(&self) -> bool {
        self.reversed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_reversed(&mut self, reversed: bool) {
        self.reversed = reversed;
    }

    pub(crate) const fn residual(&self) -> i32 {
        self.residual
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_residual(&mut self, residual: i32) {
        self.residual = residual;
    }
}

impl Default for TrackProgress {
    fn default() -> Self {
        Self {
            turn_index: -1,
            cursor: -1,
            reversed: false,
            residual: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFamily {
    Drive,
    Ship,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackInvocation {
    pub entity_id: u64,
    pub family: TrackFamily,

    pub active_gate: bool,

    pub retry: bool,
}

pub(crate) fn invocation_budget(current_speed: i32, residual: i32, retry: bool) -> i32 {
    residual.wrapping_add(if retry { 0 } else { current_speed })
}

impl TrackInvocation {

    pub(crate) fn after_process_movement(entity_id: u64, family: TrackFamily) -> Self {
        Self {
            entity_id,
            family,
            active_gate: false,
            retry: false,
        }
    }
}

impl TrackFamily {
    pub fn from_kind(kind: crate::rules::locomotor_type::LocomotorKind) -> Option<Self> {
        match kind {
            crate::rules::locomotor_type::LocomotorKind::Drive => Some(Self::Drive),
            crate::rules::locomotor_type::LocomotorKind::Ship => Some(Self::Ship),
            _ => None,
        }
    }

    fn turn(self, index: i32) -> Option<&'static TurnTrack> {
        let count = match self {
            Self::Drive => 72,
            Self::Ship => 64,
        };
        (0..count)
            .contains(&index)
            .then(|| drive_track::turn_track_at(index as usize))
            .flatten()
    }
}

impl TrackProgress {

    pub(crate) fn select_fresh(&mut self, turn_index: usize) {
        assert!(
            turn_index < 64,
            "a fresh selector is one of the 64 from/to entries"
        );
        self.turn_index = turn_index as i32;
        self.reversed = false;
    }

    pub(crate) fn accept_fresh(&mut self) {
        self.cursor = 0;
    }

    pub(crate) fn select_forced(&mut self, turn_index: i32) {
        self.turn_index = turn_index;
        self.cursor = 0;
    }

    pub(crate) fn accept_chain(&mut self, family: TrackFamily, turn_index: i32) -> bool {
        let Some(turn) = family.turn(turn_index) else {
            return false;
        };

        if turn.normal_track == 0 {
            return false;
        }
        let Some(raw) = drive_track::raw_track_meta(turn.normal_track) else {
            return false;
        };
        if raw.entry_index == 0 {
            return false;
        }
        self.turn_index = turn_index;
        self.cursor = i32::from(raw.entry_index) - 1;
        self.reversed = false;
        true
    }

    pub(crate) fn clear_selector(&mut self) {
        self.turn_index = -1;
        self.cursor = 0;
    }

    pub(crate) fn retire_selector(&mut self) {
        self.turn_index = -1;
    }

    pub(crate) fn clear_residual(&mut self) {
        self.residual = 0;
    }

    fn selected_raw(&self, family: TrackFamily) -> Option<(u8, &'static TurnTrack)> {
        let turn = family.turn(self.turn_index())?;

        let raw = if self.reversed() {
            turn.short_track
        } else {
            turn.normal_track
        };
        (raw != 0).then_some((raw, turn))
    }

    pub(crate) fn residual_step(
        &self,
        family: TrackFamily,
        current: DriveCoord,
        head: DriveCoord,
    ) -> Option<ResidualStep> {
        if self.residual() < 1 {
            return None;
        }
        let (raw, turn) = self.selected_raw(family)?;
        let point = raw_point(raw, self.cursor())?;
        if self.cursor() != 0 && point.x == 0 && point.y == 0 {
            return None;
        }
        let (dx, dy, _) =
            drive_track::transform_track_point(point.x, point.y, point.facing, turn.flags);
        let full = DriveCoord {
            x: head.x.wrapping_add(i32::from(dx)),
            y: head.y.wrapping_add(i32::from(dy)),
            z: current.z,
        };
        let (_, delta) = residual_delta(
            [
                full.x.wrapping_sub(current.x),
                full.y.wrapping_sub(current.y),
                0,
            ],
            self.residual(),
        );
        Some(ResidualStep {
            current,
            full,
            interpolated: DriveCoord {
                x: current.x.wrapping_add(delta[0]),
                y: current.y.wrapping_add(delta[1]),
                z: current.z,
            },
        })
    }
}

fn residual_delta(delta: [i32; 3], residual: i32) -> (NativeF32Bits, [i32; 3]) {
    let reciprocal = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fc2_4924_9249_2492))
        .expect("original finite reciprocal");
    let factor_bits =
        X87Chop53::store_f32(X87Chop53::mul(X87Chop53::load_i32(residual), reciprocal))
            .expect("signed residual produces a finite f32 factor");
    let factor = X87Chop53::load_f32(factor_bits).expect("stored finite factor");
    let scaled = crate::util::native_coord::interpolate([0; 3], delta, factor);
    (factor_bits, scaled)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResidualStep {
    pub current: DriveCoord,
    pub full: DriveCoord,
    pub interpolated: DriveCoord,
}

impl ResidualStep {

    pub fn choose(
        self,
        matches_current_cell: bool,
        matches_full_cell: bool,
        residual: i32,
    ) -> DriveCoord {
        if matches_current_cell || matches_full_cell {
            self.interpolated
        } else if residual > 3 {
            self.full
        } else {
            self.current
        }
    }
}

fn raw_point(raw: u8, cursor: i32) -> Option<TrackPoint> {
    let points = drive_track::raw_track_points(raw);
    let index = usize::try_from(cursor).ok()?;
    if let Some(point) = points.get(index) {
        return Some(*point);
    }
    const TERMINAL_FACING: [u8; 16] = [
        0, 0, 32, 32, 64, 96, 64, 32, 64, 64, 96, 160, 160, 64, 32, 192,
    ];
    if points.is_empty() || index != points.len() {
        return None;
    }
    Some(TrackPoint {
        x: 0,
        y: 0,
        facing: *TERMINAL_FACING.get(usize::from(raw))?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaidSample {
    pub raw_index: u8,
    pub cursor: i32,
    pub xy: [i32; 2],
    pub facing: u8,
    pub terminal: bool,
}

impl PaidSample {

    pub fn transform(
        self,
        family: TrackFamily,
        progress: &TrackProgress,
        head: DriveCoord,
    ) -> Option<([i32; 2], u8)> {
        let turn = family.turn(progress.turn_index())?;
        let (x, y, facing) = drive_track::transform_track_point(
            i16::try_from(self.xy[0]).ok()?,
            i16::try_from(self.xy[1]).ok()?,
            self.facing,
            turn.flags,
        );
        Some((
            [
                head.x.wrapping_add(i32::from(x)),
                head.y.wrapping_add(i32::from(y)),
            ],
            facing,
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrackPayment {
    Exhausted,
    Sample(PaidSample),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessPhase {
    Ready,
    PointCallbacks,
    TerminalCallbacks,
}

#[derive(Debug, Clone, Copy)]
struct PaidTrackSelection {
    raw_index: u8,
    target_facing: u8,
}

impl PaidTrackSelection {
    fn from_progress(family: TrackFamily, progress: &TrackProgress) -> Option<Self> {
        let (raw_index, turn) = progress.selected_raw(family)?;
        Some(Self {
            raw_index,
            target_facing: turn.target_facing,
        })
    }
}

#[derive(Debug)]
pub(crate) struct TrackProcess {
    family: TrackFamily,
    budget: i32,
    phase: ProcessPhase,
    selection: Option<PaidTrackSelection>,
}

impl TrackProcess {

    pub fn previous_sample(&self, cursor: i32) -> Option<PaidSample> {
        let raw_index = self.selection?.raw_index;
        let point = raw_point(raw_index, cursor.checked_sub(1)?)?;
        Some(PaidSample {
            raw_index,
            cursor: cursor - 1,
            xy: [i32::from(point.x), i32::from(point.y)],
            facing: point.facing,
            terminal: false,
        })
    }

    pub fn live_facing_sample(&self, cursor: i32) -> Option<PaidSample> {
        let raw_index = self.selection?.raw_index;
        let point = raw_point(raw_index, cursor)?;
        Some(PaidSample {
            raw_index,
            cursor,
            xy: [i32::from(point.x), i32::from(point.y)],
            facing: point.facing,
            terminal: false,
        })
    }

    pub fn begin(
        family: TrackFamily,
        progress: &TrackProgress,
        fresh_budget: i32,
        retry: bool,
    ) -> Self {
        let budget = invocation_budget(fresh_budget, progress.residual(), retry);
        Self {
            family,
            budget,
            phase: ProcessPhase::Ready,

            selection: (budget > POINT_COST)
                .then(|| PaidTrackSelection::from_progress(family, progress))
                .flatten(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn budget(&self) -> i32 {
        self.budget
    }

    pub fn chain_target_facing(&self) -> Option<u8> {
        self.selection.map(|selection| selection.target_facing)
    }

    pub fn is_at_occupation_handoff(&self, progress: &TrackProgress) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        progress.cursor() != 0
            && self
                .selection
                .and_then(|selection| drive_track::raw_track_meta(selection.raw_index))
                .is_some_and(|raw| {
                    progress.cursor() == i32::from(raw.occupation_handoff_point_index)
                })
    }

    pub fn is_at_chain_cursor(&self, progress: &TrackProgress) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        progress.cursor() != 0
            && self
                .selection
                .and_then(|selection| drive_track::raw_track_meta(selection.raw_index))
                .is_some_and(|raw| progress.cursor() == i32::from(raw.chain_index))
    }

    pub fn accept_chain(&mut self, progress: &mut TrackProgress, turn_index: i32) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        if !progress.accept_chain(self.family, turn_index) {
            return false;
        }
        self.selection = PaidTrackSelection::from_progress(self.family, progress);
        true
    }

    pub fn pay_current(&mut self, progress: &TrackProgress) -> Option<TrackPayment> {
        assert_eq!(
            self.phase,
            ProcessPhase::Ready,
            "complete the paid point's callbacks before another payment"
        );
        if self.budget <= POINT_COST {
            return Some(TrackPayment::Exhausted);
        }

        let raw_index = self.selection?.raw_index;
        let point = raw_point(raw_index, progress.cursor())?;
        self.budget = self.budget.wrapping_sub(POINT_COST);
        let terminal = progress.cursor() != 0 && point.x == 0 && point.y == 0;
        self.phase = if terminal {
            ProcessPhase::TerminalCallbacks
        } else {
            ProcessPhase::PointCallbacks
        };
        Some(TrackPayment::Sample(PaidSample {
            raw_index,
            cursor: progress.cursor(),
            xy: [i32::from(point.x), i32::from(point.y)],
            facing: point.facing,
            terminal,
        }))
    }

    pub fn finish_surviving_point(&mut self, progress: &mut TrackProgress) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        progress.cursor = progress.cursor.wrapping_add(1);
        self.phase = ProcessPhase::Ready;
        self.budget > POINT_COST
    }

    pub fn adjust_terminal_budget(&mut self, current: DriveCoord, head: DriveCoord) {
        assert_eq!(self.phase, ProcessPhase::TerminalCallbacks);
        let distance = head
            .x
            .wrapping_sub(current.x)
            .wrapping_abs()
            .wrapping_add(head.y.wrapping_sub(current.y).wrapping_abs());
        let reciprocal = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fb7_45d1_745d_1746))
            .expect("original finite reciprocal");
        let fraction = X87Chop53::mul(X87Chop53::load_i32(distance), reciprocal);
        let adjustment = X87Chop53::mul(
            X87Chop53::sub(X87Chop53::load_i32(1), fraction),
            X87Chop53::load_i32(POINT_COST),
        );
        let amount =
            X87Chop53::ftol_i64(adjustment).expect("signed XY distance refund fits i64") as i32;
        self.budget = self.budget.wrapping_add(amount);
    }

    pub fn store_residual(&self, progress: &mut TrackProgress) {
        progress.residual = self.budget;
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_process_tests.rs"]
mod tests;
