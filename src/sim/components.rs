use crate::sim::cell_kernel::{CellCoordinate, WorldCoordinate, cell_center};
use crate::sim::intern::InternedId;
use crate::util::fixed_math::SimFixed;

pub use crate::sim::movement::ground_pose::Position;
pub use crate::sim::movement::navcom::NavigationState;

pub(crate) use crate::sim::building_construction::BuildingDown;
#[cfg(any(test, feature = "test-support"))]
pub use crate::sim::building_construction::BuildingUp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum NavTargetRef {

    Cell { rx: u16, ry: u16 },

    Object { id: u64 },
}

impl NavTargetRef {
    pub fn cell(rx: u16, ry: u16) -> Self {
        Self::Cell { rx, ry }
    }

    pub fn object(id: u64) -> Self {
        Self::Object { id }
    }

    pub(crate) fn same_pointer(
        self,
        other: Self,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> bool {
        match (self, other, terrain) {
            (Self::Cell { rx: ax, ry: ay }, Self::Cell { rx: bx, ry: by }, Some(terrain)) => {
                terrain.native_fixed_cell_index(ax as i16, ay as i16)
                    == terrain.native_fixed_cell_index(bx as i16, by as i16)
            }
            _ => self == other,
        }
    }

    pub(crate) const fn object_id(self) -> Option<u64> {
        match self {
            Self::Object { id } => Some(id),
            Self::Cell { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FootPathRuntime {

    movement_timer: crate::sim::timer::CdTimer,

    blocked_timer: crate::sim::timer::CdTimer,

    path_blocked: bool,

    retries_left: u32,

    #[serde(default)]
    scold_latch: u8,
}

impl Default for FootPathRuntime {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl FootPathRuntime {

    pub(crate) const RETRY_RELOAD: u32 = 10;

    pub const fn at_frame(frame: u32) -> Self {
        Self {
            movement_timer: crate::sim::timer::CdTimer::started(frame as i32, 0),
            blocked_timer: crate::sim::timer::CdTimer::started(frame as i32, 0),
            path_blocked: false,
            retries_left: Self::RETRY_RELOAD,
            scold_latch: 0,
        }
    }

    pub(crate) fn code2_urgency(&self, frame: u32) -> u8 {
        if self.path_blocked && self.blocked_timer.expired(frame as i32) {
            2
        } else {
            1
        }
    }

    pub(crate) const fn movement_timer(&self) -> crate::sim::timer::CdTimer {
        self.movement_timer
    }

    pub(crate) const fn blocked_timer(&self) -> crate::sim::timer::CdTimer {
        self.blocked_timer
    }

    pub const fn path_blocked(&self) -> bool {
        self.path_blocked
    }

    pub(crate) fn latch_blockage(&mut self, frame: u32, delay: i32) {
        if !self.path_blocked {
            self.path_blocked = true;
            self.start_blocked(frame, delay);
        }
    }

    pub(crate) fn clear_blockage(&mut self) {
        self.path_blocked = false;
    }

    pub(crate) fn accept_destination(&mut self, frame: u32, blockage_delay: i32) {
        self.start_movement(frame, 0);
        self.start_blocked(frame, blockage_delay);
        self.path_blocked = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_path_blocked_for_test(&mut self, blocked: bool) {
        self.path_blocked = blocked;
    }

    pub(crate) const fn retries_left(&self) -> u32 {
        self.retries_left
    }

    pub(crate) fn reload_retries(&mut self) {
        self.retries_left = Self::RETRY_RELOAD;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_retries_left_for_test(&mut self, retries: u32) {
        self.retries_left = retries;
    }

    pub(crate) fn decrement_retries_left(&mut self) {
        self.retries_left -= 1;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_movement_timer_for_test(&mut self, timer: crate::sim::timer::CdTimer) {
        self.movement_timer = timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_blocked_timer_for_test(&mut self, timer: crate::sim::timer::CdTimer) {
        self.blocked_timer = timer;
    }

    pub(crate) const fn scold_latch_raw(&self) -> u8 {
        self.scold_latch
    }

    pub(crate) fn clear_scold_latch(&mut self) -> bool {
        std::mem::replace(&mut self.scold_latch, 0) != 0
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_scold_latch_for_test(&mut self, raw: u8) {
        self.scold_latch = raw;
    }

    pub(crate) fn start_movement(&mut self, frame: u32, duration: i32) {
        self.movement_timer = crate::sim::timer::CdTimer::started(frame as i32, duration);
    }

    pub(crate) fn start_blocked(&mut self, frame: u32, duration: i32) {
        self.blocked_timer = crate::sim::timer::CdTimer::started(frame as i32, duration);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DriveCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl DriveCoord {

    pub fn cell(rx: u16, ry: u16, z: i32) -> Self {
        let cell = CellCoordinate {
            x: i32::from(rx),
            y: i32::from(ry),
        };
        cell_center(cell, z).into()
    }
}

impl From<WorldCoordinate> for DriveCoord {
    fn from(point: WorldCoordinate) -> Self {
        Self {
            x: point.x,
            y: point.y,
            z: point.z,
        }
    }
}

pub(crate) const FIND_PATH_WINDOW_WORDS: usize = 24;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FootPathQueue {

    #[serde(default)]
    directions: Vec<u8>,
    #[serde(default)]
    cursor: u16,

    #[serde(default)]
    reference_cell: Option<(i16, i16)>,
}

impl FootPathQueue {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn directions(&self) -> &[u8] {
        &self.directions
    }

    pub(crate) fn cursor(&self) -> u16 {
        self.cursor
    }

    pub(crate) fn reference_cell(&self) -> Option<(i16, i16)> {
        self.reference_cell
    }

    pub(crate) fn terminate_at(&mut self, slot: usize) {
        if let Some(word) = self.directions.get_mut(slot) {
            *word = u8::MAX;
        }
    }

    pub(crate) fn exhaust(&mut self) {
        self.cursor = self.directions.len().min(u16::MAX as usize) as u16;
    }

    pub(crate) fn rebase(&mut self, reference_cell: (i16, i16)) {
        self.reference_cell = Some(reference_cell);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install(
        &mut self,
        reference: (u16, u16),
        path: &[(u16, u16)],
        first_destination: usize,
    ) {
        let mut from = (reference.0 as i16, reference.1 as i16);
        let words: Vec<_> = path
            .iter()
            .skip(first_destination)
            .map(|&to| {
                let direction = direction_from_step(from, to);
                from = (to.0 as i16, to.1 as i16);
                i32::from(direction)
            })
            .collect();
        self.install_directions(&words, false);
        self.rebase((reference.0 as i16, reference.1 as i16));
    }

    pub(crate) fn install_directions(&mut self, directions: &[i32], retain_head: bool) {
        let head = self.directions.get(usize::from(self.cursor)).copied();
        self.directions.clear();
        if retain_head {
            self.directions.push(head.unwrap_or(u8::MAX));
        }
        self.directions.extend(
            directions
                .iter()
                .take(FIND_PATH_WINDOW_WORDS - usize::from(retain_head))
                .map(|&dir| dir as u8),
        );
        self.cursor = 0;
    }

    pub(crate) fn accept(&mut self, endpoint: (i16, i16), consumed_directions: usize) {
        self.reference_cell = Some(endpoint);
        self.consume(consumed_directions);
    }

    pub(crate) fn consume(&mut self, consumed_directions: usize) {
        let cursor = usize::from(self.cursor)
            .saturating_add(consumed_directions)
            .min(self.directions.len());
        self.cursor = cursor.min(u16::MAX as usize) as u16;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_cursor_for_test(&mut self, cursor: u16) {
        self.cursor = cursor;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_reference_cell_for_test(&mut self, reference_cell: Option<(i16, i16)>) {
        self.reference_cell = reference_cell;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_direction_for_test(&mut self, slot: usize, direction: u8) {
        if let Some(word) = self.directions.get_mut(slot) {
            *word = direction;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_directions_for_test(&mut self, directions: Vec<u8>) {
        self.directions = directions;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(
        directions: Vec<u8>,
        cursor: u16,
        reference_cell: Option<(i16, i16)>,
    ) -> Self {
        Self {
            directions,
            cursor,
            reference_cell,
        }
    }

    fn walk_words(start: (i16, i16), words: &[u8]) -> Vec<(i16, i16)> {
        let mut cell = start;
        words
            .iter()
            .map_while(|&direction| {
                let (dx, dy) =
                    *crate::util::direction::DIRECTION_DELTAS.get(usize::from(direction))?;
                cell = (
                    cell.0.wrapping_add(dx as i16),
                    cell.1.wrapping_add(dy as i16),
                );
                Some(cell)
            })
            .collect()
    }

    pub fn remaining_cells_from(&self, head: (i16, i16)) -> Vec<(i16, i16)> {
        Self::walk_words(head, self.remaining_directions())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn route_cells(&self) -> Vec<(u16, u16)> {
        self.reference_cell
            .into_iter()
            .chain(self.remaining_cells_from(self.reference_cell.unwrap_or((0, 0))))
            .map(|(x, y)| (x as u16, y as u16))
            .collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn installed_cells(&self, start: (u16, u16)) -> Vec<(u16, u16)> {
        std::iter::once((start.0 as i16, start.1 as i16))
            .chain(Self::walk_words(
                (start.0 as i16, start.1 as i16),
                &self.directions,
            ))
            .map(|(x, y)| (x as u16, y as u16))
            .collect()
    }

    pub fn remaining_directions(&self) -> &[u8] {
        let suffix = &self.directions[usize::from(self.cursor).min(self.directions.len())..];
        &suffix[..suffix
            .iter()
            .position(|&direction| direction == u8::MAX)
            .unwrap_or(suffix.len())]
    }

    pub(crate) fn clear_live_head(&mut self) {
        let cursor = usize::from(self.cursor).min(self.directions.len());
        if cursor == self.directions.len() {
            self.directions.push(u8::MAX);
        } else {
            self.directions[cursor] = u8::MAX;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FootSpeedState {

    applied_fraction: crate::util::native_x87::NativeF64Bits,

    crate_multiplier: crate::util::native_x87::NativeF64Bits,

    crush_slowdown: bool,

    #[serde(default)]
    attached: bool,

    #[serde(default)]
    limpeted: bool,
}

impl Default for FootSpeedState {
    fn default() -> Self {
        Self {
            applied_fraction: crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO,
            crate_multiplier: crate::util::native_x87::NativeF64Bits::ONE,
            crush_slowdown: false,
            attached: false,
            limpeted: false,
        }
    }
}

impl FootSpeedState {
    pub fn crush_slowdown(&self) -> bool {
        self.crush_slowdown
    }

    pub(crate) fn arm_crush_slowdown(&mut self) {
        self.crush_slowdown = true;
    }

    pub(crate) fn clear_crush_slowdown(&mut self) {
        self.crush_slowdown = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_crush_slowdown_for_test(&mut self, active: bool) {
        self.crush_slowdown = active;
    }

    pub fn crate_multiplier(&self) -> crate::util::native_x87::NativeF64Bits {
        self.crate_multiplier
    }

    pub(crate) fn attached(&self) -> bool {
        self.attached
    }

    pub(crate) fn set_attached(&mut self, attached: bool) {
        self.attached = attached;
    }

    pub(crate) fn limpeted(&self) -> bool {
        self.limpeted
    }

    pub(crate) fn sync_limpets(&mut self, limpets: &crate::sim::limpet::Limpets) {
        self.limpeted = limpets.is_attached();
    }

    pub fn applied_fraction(&self) -> SimFixed {
        let stored = self.applied_fraction.bits();
        if stored == crate::util::native_x87::NativeF64Bits::ONE.bits() {
            crate::util::fixed_math::SIM_ONE
        } else {

            let exponent = ((stored >> 52) & 0x7ff) as i32;
            let mantissa = stored & ((1 << 52) - 1);
            let significand = if exponent == 0 {
                mantissa
            } else {
                mantissa | (1 << 52)
            };
            let shift = 1075 - i64::from(exponent.max(1)) - 16;
            SimFixed::from_bits(if shift >= 64 {
                0
            } else {
                (significand >> shift) as i32
            })
        }
    }

    pub fn native_applied_fraction(&self) -> crate::util::native_x87::NativeF64Bits {
        self.applied_fraction
    }

    pub(crate) fn speed_fraction_is_positive(&self) -> bool {
        let bits = self.applied_fraction.bits();

        bits > 0 && bits <= 0x7ff0_0000_0000_0000
    }

    pub(crate) fn set_speed_fraction(&mut self, fraction: SimFixed) {
        let fraction = fraction.clamp(
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ONE,
        );

        self.set_speed_fraction_native_bits(fraction.to_num::<f64>().to_bits());
    }

    pub(crate) fn stored_speed_fraction(
        requested: crate::util::native_x87::NativeF64Bits,
    ) -> crate::util::native_x87::NativeF64Bits {
        use crate::util::native_x87::NativeF64Bits;
        const INFINITY_BITS: u64 = 0x7ff0_0000_0000_0000;
        let bits = requested.bits();
        if bits >> 63 != 0 || bits == 0 || bits > INFINITY_BITS {

            NativeF64Bits::POSITIVE_ZERO
        } else if bits >= NativeF64Bits::ONE.bits() {
            NativeF64Bits::ONE
        } else {
            requested
        }
    }

    pub fn set_speed_fraction_native_bits(&mut self, bits: u64) {
        self.applied_fraction =
            Self::stored_speed_fraction(crate::util::native_x87::NativeF64Bits::from_bits(bits));
    }

    pub(crate) fn above_tenth(&self) -> bool {
        let bits = self.applied_fraction.bits();
        bits > 0x3fb9_9999_9999_999a && bits <= 0x7ff0_0000_0000_0000
    }

    pub(crate) fn above_eight_tenths(&self) -> bool {
        let bits = self.applied_fraction.bits();
        bits > 0x3fe9_9999_9999_999a && bits <= 0x7ff0_0000_0000_0000
    }

    pub fn accept_speed_crate(
        &mut self,
        multiplier: crate::util::native_x87::NativeF64Bits,
    ) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF64Bits};
        if self.crate_multiplier != NativeF64Bits::ONE {
            return false;
        }
        self.crate_multiplier = X::store_f64_masked_chop(X::mul(
            X::load_f64(self.crate_multiplier),
            X::load_f64(multiplier),
        ));
        true
    }
}

pub use crate::sim::movement::track_process::TrackProgress;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AnimClassSpawnDescriptor {

    pub type_name: InternedId,

    pub rx: u16,
    pub ry: u16,

    pub sub_x: SimFixed,
    pub sub_y: SimFixed,

    pub z: u8,

    pub delay: u16,

    pub loop_count: i32,

    pub draw_flags: u32,

    pub z_adjust: i32,

    pub reverse: bool,

    #[serde(default)]
    pub use_cell_drawer: bool,

    #[serde(default)]
    pub terrain_attached: bool,

    pub draw_runtime: crate::sim::anim_class::AnimDrawRuntime,

    #[serde(default)]
    pub owner: Option<u64>,
}

impl AnimClassSpawnDescriptor {
    pub fn new(
        type_name: InternedId,
        rx: u16,
        ry: u16,
        sub_x: SimFixed,
        sub_y: SimFixed,
        z: u8,
    ) -> Self {
        Self {
            type_name,
            rx,
            ry,
            sub_x,
            sub_y,
            z,
            delay: 0,
            loop_count: 1,
            draw_flags: 0,
            z_adjust: 0,
            reverse: false,
            use_cell_drawer: false,
            terrain_attached: false,
            draw_runtime: crate::sim::anim_class::AnimDrawRuntime::default(),
            owner: None,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BaleDepositEvent {

    pub building_id: u64,

    pub tick: u64,

    pub drained: bool,

    pub empty: bool,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct BunkerWallAnimEvent {

    pub building_id: u64,

    pub up: bool,

    pub damaged: bool,
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::sim::movement::DriveLocomotionRuntime;

    #[test]
    fn test_types_are_send_sync() {

        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Position>();
        assert_send_sync::<crate::sim::combat::Health>();
        assert_send_sync::<BuildingUp>();
        assert_send_sync::<crate::sim::movement::locomotor::LocomotorState>();
        assert_send_sync::<NavigationState>();
        assert_send_sync::<DriveLocomotionRuntime>();
    }

    #[test]
    fn drive_locomotion_hash_changes_when_runtime_state_changes() {
        use std::hash::{Hash, Hasher};

        fn hash_drive(drive: &DriveLocomotionRuntime) -> u64 {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            drive.hash(&mut hasher);
            hasher.finish()
        }

        let drive_a = DriveLocomotionRuntime::default();
        let drive_b = DriveLocomotionRuntime::default()
            .with_destination_for_test(Some(DriveCoord::cell(45, 40, 0)))
            .with_track_for_test(TrackProgress::for_test(-1, -1, false, 6));

        assert_ne!(hash_drive(&drive_a), hash_drive(&drive_b));
    }
}

pub(crate) fn direction_from_step(from: (i16, i16), to: (u16, u16)) -> u8 {
    let dx = i32::from(to.0 as i16) - i32::from(from.0);
    let dy = i32::from(to.1 as i16) - i32::from(from.1);
    crate::util::direction::direction_from_delta(dx, dy)
        .unwrap_or(crate::util::direction::TUBE_STEP_DIRECTION)
}
