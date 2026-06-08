use crate::sim::components::DriveCoord;
use crate::sim::timer::CdTimer;
use crate::util::fixed_math::SimFixed;

pub(crate) const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

pub(crate) const TUNNEL_MOVEMENT_SPEED: i32 = 19;

pub(crate) const TUNNEL_DEPTH_Z: i32 = -0x100;

pub const TUNNEL_DIG_Z_ADJUST_ROWS: i32 = 45;

pub(crate) const TUNNEL_ARRIVAL_RADIUS: i32 = 0x14;

pub(crate) const TUNNEL_SURFACE_EFFECT_HEIGHT: i32 = -0x32;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum TunnelState {
    #[default]
    Idle,
    PreDigIn,
    DiggingIn,
    DugIn,
    Digging,
    PreDigOut,
    DiggingOut,
    DugOut,
}

impl TunnelState {

    pub(crate) const fn raw(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DigEffects {
    pub(crate) dig_in: bool,
    pub(crate) anim: bool,
}

impl DigEffects {

    pub(crate) const DIG_IN: Self = Self {
        dig_in: true,
        anim: true,
    };

    pub(crate) const SURFACING: Self = Self {
        dig_in: false,
        anim: false,
    };

    pub(crate) const DIG_OUT: Self = Self {
        dig_in: false,
        anim: true,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TunnelRuntime {

    state: TunnelState,

    destination: DriveCoord,

    dig_timer: CdTimer,

    dig_timer_rate: i32,
}

impl TunnelRuntime {

    pub(crate) fn constructed(binary_frame: u32) -> Self {
        Self {
            state: TunnelState::Idle,
            destination: NULL_COORD,
            dig_timer: CdTimer::started(binary_frame as i32, 0),
            dig_timer_rate: 0,
        }
    }

    pub fn state(&self) -> TunnelState {
        self.state
    }

    pub(crate) fn set_state(&mut self, state: TunnelState) {
        self.state = state;
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.state != TunnelState::Idle
    }

    pub(crate) fn destination_or(&self, location: DriveCoord) -> DriveCoord {
        if self.is_moving() {
            self.destination
        } else {
            location
        }
    }

    pub(crate) fn raw_destination(&self) -> DriveCoord {
        self.destination
    }

    pub(crate) fn set_destination(&mut self, destination: DriveCoord) {
        self.destination = destination;
    }

    pub(crate) fn start_dig_timer(&mut self, binary_frame: u32, frames: i32) {
        self.dig_timer = CdTimer::started(binary_frame as i32, frames);
        self.dig_timer_rate = frames;
    }

    pub(crate) fn dig_timer_done(&self, binary_frame: u32) -> bool {
        self.dig_timer_rate == 0 || self.dig_timer.remaining(binary_frame as i32) == 0
    }

    pub fn dig_progress(&self, binary_frame: u32) -> f32 {
        if self.dig_timer_rate == 0 {
            return 1.0;
        }
        let left = self.dig_timer.remaining(binary_frame as i32);
        (self.dig_timer_rate - left) as f32 / self.dig_timer_rate as f32
    }

    pub fn draw_z_adjust(&self, binary_frame: u32, body_facing: u16, floor_rows: i32) -> i32 {
        let depth = TUNNEL_DIG_Z_ADJUST_ROWS;

        let progress = if self.dig_timer_rate == 0 {
            1.0
        } else {
            let left = self.dig_timer.remaining(binary_frame as i32);
            f64::from(self.dig_timer_rate - left) / f64::from(self.dig_timer_rate)
        };
        let ramp = |scale: f64| (f64::from(depth) * scale + f64::from(floor_rows)) as i32;
        match self.state {
            TunnelState::DiggingIn => {
                let facing = ((u32::from(body_facing) >> 7) + 1) >> 1 & 0xFF;
                if (71..=139).contains(&facing) {
                    floor_rows.wrapping_add(depth)
                } else {
                    ramp(progress)
                }
            }
            TunnelState::DugIn | TunnelState::Digging | TunnelState::PreDigOut => {
                floor_rows.wrapping_add(depth)
            }
            TunnelState::DiggingOut => ramp(1.0 - progress),
            TunnelState::Idle | TunnelState::PreDigIn | TunnelState::DugOut => 0,
        }
    }

    pub fn underground(&self) -> bool {
        self.state == TunnelState::Digging
    }

    pub(crate) fn blocks_fire(&self) -> bool {
        self.is_moving()
    }

    pub(crate) fn is_surfacing(&self) -> bool {
        matches!(self.state, TunnelState::PreDigOut | TunnelState::DiggingOut)
    }

    pub fn has_shadow(&self) -> bool {
        matches!(
            self.state,
            TunnelState::Idle
                | TunnelState::PreDigIn
                | TunnelState::DiggingIn
                | TunnelState::DiggingOut
                | TunnelState::DugOut
        )
    }

    pub fn draw_tilt(&self, binary_frame: u32) -> Option<f32> {
        use std::f32::consts::FRAC_PI_2;
        let progress = || self.dig_progress(binary_frame);
        Some(match self.state {
            TunnelState::Idle => return None,
            TunnelState::DiggingIn => progress() * FRAC_PI_2,
            TunnelState::DugIn => FRAC_PI_2,
            TunnelState::PreDigOut => -FRAC_PI_2,
            TunnelState::DiggingOut => (1.0 - progress()) * -FRAC_PI_2,
            TunnelState::DugOut => (1.0 - progress()) * FRAC_PI_2,
            TunnelState::PreDigIn | TunnelState::Digging => 0.0,
        })
    }

    pub(crate) fn stop_moving(&mut self) -> bool {
        match self.state {
            TunnelState::Idle => return false,
            TunnelState::Digging => return true,
            TunnelState::DiggingIn => self.state = TunnelState::DugOut,
            TunnelState::DugIn => self.state = TunnelState::PreDigOut,
            TunnelState::PreDigIn
            | TunnelState::PreDigOut
            | TunnelState::DiggingOut
            | TunnelState::DugOut => {}
        }
        self.destination = NULL_COORD;
        false
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(state: TunnelState, destination: DriveCoord) -> Self {
        Self {
            state,
            destination,
            ..Self::constructed(0)
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test_dig(state: TunnelState, start_frame: u32, frames: i32) -> Self {
        let mut runtime = Self::constructed(start_frame);
        runtime.set_state(state);
        runtime.start_dig_timer(start_frame, frames);
        runtime
    }
}

pub(crate) fn dig_in_frames(rot: i32, tunnel_speed: SimFixed) -> i32 {
    if rot == 0 || tunnel_speed == SimFixed::ZERO {
        return i32::MIN;
    }
    let frames = SimFixed::from_num(64) / SimFixed::from_num(rot) / tunnel_speed;
    frames.to_num::<i32>()
}

pub(crate) fn dig_out_frames(rot: i32) -> i32 {
    if rot == 0 {
        return i32::MIN;
    }
    (SimFixed::from_num(64) / SimFixed::from_num(rot)).to_num::<i32>()
}

pub(crate) fn vertical_step(current_speed: i32, tunnel_speed: SimFixed) -> i32 {
    let step = (SimFixed::saturating_from_num(current_speed) * tunnel_speed).to_num::<i32>();
    if step < 6 { 5 } else { step }
}

pub(crate) fn facing_toward(from: DriveCoord, to: DriveCoord) -> u16 {
    crate::util::direction_tables::facing16_from_delta(
        to.x.wrapping_sub(from.x),
        to.y.wrapping_sub(from.y),
    )
}

pub(crate) fn underground_step(from: DriveCoord, to: DriveCoord) -> DriveCoord {
    let [x, y] = crate::util::native_trig::facing_step_world_xy(
        [from.x, from.y],
        facing_toward(from, to),
        TUNNEL_MOVEMENT_SPEED,
    );
    DriveCoord { x, y, z: from.z }
}

pub(crate) fn within_arrival_radius(from: DriveCoord, to: DriveCoord) -> bool {
    crate::util::native_x87::sqrt_approx_length([
        to.x.wrapping_sub(from.x),
        to.y.wrapping_sub(from.y),
    ]) < TUNNEL_ARRIVAL_RADIUS
}

pub(crate) fn beyond_cell_diagonal(from: DriveCoord, to: DriveCoord) -> bool {
    use crate::util::native_x87::{X87Chop53, X87Ordering, sqrt_approx_f32, sqrt_approx_length};
    let distance = sqrt_approx_length([from.y.wrapping_sub(to.y), from.x.wrapping_sub(to.x)]);
    let diagonal = sqrt_approx_f32(X87Chop53::load_i32(2 * 256 * 256))
        .and_then(X87Chop53::load_f32)
        .expect("Sqrt_Approx of a finite square is finite");
    X87Chop53::compare(diagonal, X87Chop53::load_i32(distance)) == X87Ordering::Less
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    const fn coord(x: i32, y: i32, z: i32) -> DriveCoord {
        DriveCoord { x, y, z }
    }

    #[test]
    fn stop_moving_follows_the_state_table() {
        let target = coord(0x1080, 0x2080, 0);
        for (from, to, searches, cleared) in [
            (TunnelState::DiggingIn, TunnelState::DugOut, false, true),
            (TunnelState::DugIn, TunnelState::PreDigOut, false, true),
            (TunnelState::PreDigIn, TunnelState::PreDigIn, false, true),
            (TunnelState::Digging, TunnelState::Digging, true, false),
            (TunnelState::Idle, TunnelState::Idle, false, false),
        ] {
            let mut runtime = TunnelRuntime::for_test(from, target);
            assert_eq!(runtime.stop_moving(), searches, "{from:?}");
            assert_eq!(runtime.state(), to, "{from:?}");
            assert_eq!(runtime.raw_destination() == NULL_COORD, cleared, "{from:?}");
        }
    }

    #[test]
    fn dig_arithmetic_truncates_and_floors() {
        assert_eq!(vertical_step(0, SimFixed::ONE), 5);
        assert_eq!(vertical_step(6, SimFixed::ONE), 6);
        assert_eq!(vertical_step(9, SimFixed::from_num(1.5)), 13);
        assert_eq!(dig_in_frames(5, SimFixed::ONE), 12);
        assert_eq!(dig_in_frames(5, SimFixed::from_num(2)), 6);
        assert_eq!(dig_out_frames(7), 9);
    }

    #[test]
    fn underground_step_heads_for_the_destination() {
        let from = coord(0x1000, 0x1000, TUNNEL_DEPTH_Z);
        let east = underground_step(from, coord(0x1800, 0x1000, 0));
        assert_eq!((east.x - from.x, east.y - from.y, east.z), (19, 0, -0x100));
        assert!(within_arrival_radius(from, coord(0x1010, 0x1000, 0)));
        assert!(!within_arrival_radius(from, coord(0x1020, 0x1000, 0)));
    }
}
