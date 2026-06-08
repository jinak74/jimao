use super::JumpjetRuntime;
use crate::rules::jumpjet_params::JumpjetParams;
use crate::sim::movement::facing_class::FacingClass;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::{
    LEPTON_DELTAS, dir_from_facing16, radians_from_facing16, round_facing16_to_8,
};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering, X87Value};
use crate::util::retail_trig::TrigTable;

const ARRIVAL_RADIUS: i32 = 20;

const CELL_OBJECT_LIFT: i32 = 0x55;

const TWO_PI: u64 = 0x4019_21FB_5444_2D18;

const FIFTEEN: u64 = 0x402E_0000_0000_0000;

const ONE_AND_A_HALF: u64 = 0x3FF8_0000_0000_0000;

const THREE_QUARTERS: u64 = 0x3FE8_0000_0000_0000;

const ONE: u64 = 0x3FF0_0000_0000_0000;

pub(crate) const STATE_GROUND: i32 = 0;
pub(crate) const STATE_ASCEND: i32 = 1;
pub(crate) const STATE_HOLD: i32 = 2;
pub(crate) const STATE_TRANSLATE: i32 = 3;
pub(crate) const STATE_DESCEND: i32 = 4;

pub(crate) const STATE_CRASH: i32 = 5;

pub(crate) const STATE_CRASHED: i32 = 6;

const CRASH_TARGET_HEIGHT: i32 = -5;

const CRASH_SPIN: u16 = 0x2D00;

const ONE_F32: u32 = 0x3F80_0000;

const LAND_WATER: u8 = 2;
const LAND_BEACH: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct JumpjetFlightParams {

    turn_rate: i32,

    speed: i32,

    climb_bits: u32,

    crash_bits: u32,

    height: i32,

    accel_bits: u32,

    wobbles_bits: u32,

    deviation: i32,

    no_wobbles: bool,
}

impl JumpjetFlightParams {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn turn_rate(&self) -> i32 {
        self.turn_rate
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn speed(&self) -> i32 {
        self.speed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_speed_for_test(&mut self, speed: i32) {
        self.speed = speed;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn climb_bits(&self) -> u32 {
        self.climb_bits
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn crash_bits(&self) -> u32 {
        self.crash_bits
    }

    pub(crate) const fn height(&self) -> i32 {
        self.height
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_height_for_test(&mut self, height: i32) {
        self.height = height;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn accel_bits(&self) -> u32 {
        self.accel_bits
    }

    #[cfg(all(feature = "phobos", any(test, feature = "test-support")))]
    pub(crate) const fn wobbles_bits(&self) -> u32 {
        self.wobbles_bits
    }

    #[cfg(all(feature = "phobos", any(test, feature = "test-support")))]
    pub(crate) const fn deviation(&self) -> i32 {
        self.deviation
    }

    #[cfg(all(feature = "phobos", any(test, feature = "test-support")))]
    pub(crate) const fn no_wobbles(&self) -> bool {
        self.no_wobbles
    }
}

impl JumpjetFlightParams {

}

impl Default for JumpjetFlightParams {
    fn default() -> Self {
        Self::link(&JumpjetParams::default())
    }
}

impl JumpjetFlightParams {

    pub fn link(params: &JumpjetParams) -> Self {
        Self {
            turn_rate: params.turn_rate,
            speed: params.speed.to_num::<i32>(),
            climb_bits: params.climb.to_bits(),
            crash_bits: params.crash.to_bits(),
            height: params.height.max(2 * GROUND_LEVEL_HEIGHT_LEPTONS),
            accel_bits: params.accel.to_bits(),
            wobbles_bits: params.wobbles.to_bits(),
            deviation: params.deviation,
            no_wobbles: params.no_wobbles,
        }
    }

    pub fn linked_facing(&self) -> FacingClass {
        FacingClass::new(0x4000, self.turn_rate)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct JumpjetFlight {

    facing: FacingClass,

    current_speed_bits: u64,

    target_speed_bits: u64,

    target_height: i32,

    bob_phase_bits: u64,
}

impl JumpjetFlight {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn facing(&self) -> &FacingClass {
        &self.facing
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn facing_mut(&mut self) -> &mut FacingClass {
        &mut self.facing
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn current_speed_bits(&self) -> u64 {
        self.current_speed_bits
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_current_speed_bits_for_test(&mut self, current_speed_bits: u64) {
        self.current_speed_bits = current_speed_bits;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn target_speed_bits(&self) -> u64 {
        self.target_speed_bits
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn target_height(&self) -> i32 {
        self.target_height
    }

    pub(crate) fn lift_to(&mut self, height: i32) {
        self.target_height = height;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_target_height_for_test(&mut self, target_height: i32) {
        self.target_height = target_height;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn bob_phase_bits(&self) -> u64 {
        self.bob_phase_bits
    }
}

impl JumpjetFlight {
    pub fn linked(params: &JumpjetFlightParams) -> Self {
        Self {
            facing: params.linked_facing(),
            current_speed_bits: 0,
            target_speed_bits: 0,
            target_height: 0,
            bob_phase_bits: 0,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn target_speed(&self) -> f64 {
        f64::from_bits(self.target_speed_bits)
    }
}

impl Default for JumpjetFlight {
    fn default() -> Self {
        Self::linked(&JumpjetFlightParams::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlightOwnerKind {
    Unit,
    Infantry,
    Aircraft,
    Other,
}

impl FlightOwnerKind {
    pub(crate) fn of(category: crate::map::entities::EntityCategory) -> Self {
        use crate::map::entities::EntityCategory;
        match category {
            EntityCategory::Unit => Self::Unit,
            EntityCategory::Infantry => Self::Infantry,
            EntityCategory::Aircraft => Self::Aircraft,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum JumpjetBridgeDeck {
    Fixed(i32),
    Legacy,
}

impl JumpjetBridgeDeck {
    fn above(self, ground: i32) -> i32 {
        match self {
            Self::Fixed(z) => z,
            Self::Legacy => ground.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS),
        }
    }
}

pub(crate) trait JumpjetFlightHost {

    fn smooth_facing(&self) -> bool {
        false
    }

    fn land_nearby_range(&self) -> i32 {
        0
    }

    fn owner_id(&self) -> u64 {
        0
    }

    fn landing_cell_claimed_by(&self, _cell: (i16, i16)) -> Option<u64> {
        None
    }

    fn binary_frame(&self) -> u32;
    fn trig(&self) -> &TrigTable;
    fn owner_kind(&self) -> FlightOwnerKind;

    fn has_installed_jumpjet(&self) -> bool;

    fn is_object_alive(&self) -> bool;

    fn visibility_tail(&mut self, runtime: &mut JumpjetRuntime);
    fn marked(&self) -> bool;

    fn replace_marked_byte(&mut self, marked: bool) -> bool;

    fn location(&self) -> [i32; 3];

    fn set_location(&mut self, coord: [i32; 3]);

    fn set_z(&mut self, z: i32);

    fn height_above_ground(&self) -> i32;

    fn on_bridge(&self) -> bool;

    fn grounded_reset(&mut self);

    fn floor_height(&self, xy: [i32; 2]) -> i32;

    fn cell_high_bridge(&self, xy: [i32; 2]) -> bool;
    fn high_bridge_deck(&self, xy: [i32; 2]) -> Option<JumpjetBridgeDeck> {
        self.cell_high_bridge(xy).then_some(JumpjetBridgeDeck::Legacy)
    }

    fn cell_top_height(&self, xy: [i32; 2]) -> i32;

    fn cell_land_type(&self, xy: [i32; 2]) -> u8;

    fn balloon_hover(&self) -> bool;

    fn has_target(&self) -> bool;

    fn piggyback_active(&self) -> bool;

    fn piggyback_arrival(&mut self, runtime: &mut JumpjetRuntime);

    fn simple_deployer(&self) -> bool;

    fn type_flag_6ad(&self) -> bool;

    fn set_speed_fraction(&mut self, fraction_bits: u64);

    fn arrival_notify(&mut self);

    fn snap_body_facing(&mut self, facing: u16);

    fn hold_target_facing(&self) -> Option<u16>;

    fn cell_of(&self, xy: [i32; 2]) -> (i16, i16);

    fn body_facing(&self) -> u16;

    fn random_direction(&mut self) -> u32;

    fn air_slot_taken_at(&mut self, cell: (i16, i16)) -> bool;

    fn holds_air_slot_at(&self, cell: (i16, i16)) -> bool;

    fn air_slot_empty_at(&self, cell: (i16, i16)) -> bool;

    fn tracker_cell(&self) -> (i16, i16);
    fn tracker_add(&mut self);
    fn tracker_update(&mut self, cell: (i16, i16));

    fn claim_air_slot_at(&mut self, cell: (i16, i16));

    fn release_air_slot_at(&mut self, cell: (i16, i16));

    fn set_destination_cell(&mut self, cell: (i16, i16), runtime: &mut JumpjetRuntime);

    fn can_enter_cell(&self, cell: (i16, i16)) -> i32;

    fn sub_cell_free(&self, cell: (i16, i16), sub_cell: i32, bridge: bool) -> bool;

    fn mission_is_seven(&self) -> bool;

    fn stop_moving(&mut self, runtime: &mut JumpjetRuntime) -> i32;

    fn factory_contact_notify(&mut self, runtime: &mut JumpjetRuntime);

    fn cell_high_bridge_at(&self, cell: (i16, i16)) -> bool;

    fn begin_landing(&mut self, destination: [i32; 3]);

    fn deploy_latched(&self) -> bool;

    fn deploy_facing(&self) -> Option<u16>;

    fn touchdown(&mut self, runtime: &mut JumpjetRuntime) -> bool;

    fn finish_touchdown(&mut self, runtime: &mut JumpjetRuntime);

    fn crashing(&self) -> bool;

    fn in_bounds(&self, cell: (i16, i16)) -> bool;

    fn crash_relocate(&mut self, coord: [i32; 3]);

    fn mark(&mut self, put: bool);

    fn crash_impact(&mut self);

    fn crash_latched(&mut self);

    fn cell_coords(&self, cell: (i16, i16)) -> [i32; 3];

    fn dropped(&self) -> bool;

    fn crush_below(&mut self, runtime: &mut JumpjetRuntime) -> bool;

    fn jumpjet_type(&self) -> bool;

    fn wheel_clear(&self, cell: (i16, i16)) -> bool;

    fn sink(&mut self, runtime: &mut JumpjetRuntime);

    fn null_destination(&mut self, runtime: &mut JumpjetRuntime);

    fn clear_drop_credit(&mut self);

    fn set_on_bridge(&mut self);
}

fn zero() -> X87Value {
    X87Chop53::load_i32(0)
}

fn int(value: i32) -> X87Value {
    X87Chop53::load_i32(value)
}

fn double(bits: u64) -> X87Value {
    X87Chop53::load_f64(NativeF64Bits::from_bits(bits)).unwrap_or_else(|_| zero())
}

fn single(bits: u32) -> X87Value {
    X87Chop53::load_f32(NativeF32Bits::from_bits(bits)).unwrap_or_else(|_| zero())
}

fn store_double(value: X87Value) -> u64 {
    X87Chop53::store_f64(value).map_or(0, |bits| bits.bits())
}

fn ordering(lhs: X87Value, rhs: X87Value) -> X87Ordering {
    X87Chop53::compare(lhs, rhs)
}

fn native_cell(value: i32) -> i16 {
    (value.wrapping_add((value >> 31) & 0xFF) >> 8) as i16
}

fn reference_height(
    flight: &JumpjetFlight,
    host: &impl JumpjetFlightHost,
    location: [i32; 3],
) -> i32 {
    let here_xy = [location[0], location[1]];
    let mut here = host.cell_top_height(here_xy);
    let here_bridge = host.high_bridge_deck(here_xy);
    match here_bridge {
        Some(JumpjetBridgeDeck::Fixed(deck)) => here = here.max(deck),
        Some(JumpjetBridgeDeck::Legacy) => here = here.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS),
        None => {}
    }
    if ordering(double(flight.current_speed_bits), zero()) != X87Ordering::Greater {
        return here;
    }

    let direction = dir_from_facing16(flight.facing.current(host.binary_frame()));
    let (dx, dy) = LEPTON_DELTAS[usize::from(direction)];
    let ahead_xy = [location[0].wrapping_add(dx), location[1].wrapping_add(dy)];
    let mut ahead = host.cell_top_height(ahead_xy);
    match host.high_bridge_deck(ahead_xy) {
        Some(JumpjetBridgeDeck::Fixed(deck)) => ahead = ahead.max(deck),
        Some(JumpjetBridgeDeck::Legacy) if matches!(here_bridge, Some(JumpjetBridgeDeck::Fixed(_))) => {
            ahead = ahead.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS);
        }
        Some(JumpjetBridgeDeck::Legacy) => here = here.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS),
        None => {}
    }
    if ahead > here {
        ahead
    } else {
        ahead.wrapping_add(here) / 2
    }
}

pub(crate) fn update_coordinates_and_altitude(
    phase: i32,
    destination: [i32; 3],
    params: &JumpjetFlightParams,
    flight: &mut JumpjetFlight,
    host: &mut impl JumpjetFlightHost,
) {
    let hold_or_translate = matches!(phase, STATE_HOLD | STATE_TRANSLATE);

    let lifted = !hold_or_translate;
    let saved_marked = host.marked();
    if lifted {
        host.mark(false);
    } else {
        host.replace_marked_byte(false);
    }

    let cap = int(params.speed);
    let target = double(flight.target_speed_bits);
    let mut current = double(flight.current_speed_bits);
    if ordering(target, current) == X87Ordering::Greater {
        let next = X87Chop53::add(single(params.accel_bits), current);
        current = if ordering(next, cap) == X87Ordering::Less {
            next
        } else {
            cap
        };
    }
    if ordering(target, current) == X87Ordering::Less {
        let braking = X87Chop53::mul(single(params.accel_bits), double(ONE_AND_A_HALF));
        let next = X87Chop53::sub(current, braking);
        current = if ordering(next, zero()) == X87Ordering::Greater {
            next
        } else {
            zero()
        };
    }
    flight.current_speed_bits = store_double(current);

    host.set_speed_fraction(X87Chop53::div(current, cap).map_or(0, store_double));

    let location = host.location();
    let same_cell = native_cell(destination[0]) == native_cell(location[0])
        && native_cell(destination[1]) == native_cell(location[1]);

    let bob = if hold_or_translate && !params.no_wobbles {
        let step = X87Chop53::div(double(FIFTEEN), single(params.wobbles_bits))
            .and_then(|period| X87Chop53::div(double(TWO_PI), period))
            .unwrap_or_else(|_| zero());
        X87Chop53::add(step, double(flight.bob_phase_bits))
    } else {
        zero()
    };
    flight.bob_phase_bits = store_double(bob);
    let bob_target = X87Chop53::ftol_i32_low_masked(X87Chop53::add(
        X87Chop53::mul(host.trig().sin_from_table(bob), int(params.deviation)),
        int(flight.target_height),
    ));

    let z = location[2];
    let xy = [location[0], location[1]];
    let mut ground = host.floor_height(xy);
    if let Some(bridge) = host.high_bridge_deck(xy) {
        let deck = bridge.above(ground);
        let deck_approach = X87Chop53::sub(int(deck), single(params.crash_bits));
        if ordering(deck_approach, int(z)) != X87Ordering::Greater {
            ground = deck;
        }
    }
    let reference =
        if matches!(phase, STATE_DESCEND | STATE_GROUND) || (same_cell && !host.balloon_hover()) {
            ground
        } else {
            reference_height(flight, host, location)
        };

    let climb = single(params.climb_bits);
    let mut altitude = z.wrapping_sub(reference);
    let mut new_z = None;
    if altitude < bob_target {
        let mut height = host.height_above_ground();
        if let Some(bridge) = host.high_bridge_deck(xy)
            && !host.on_bridge()
        {
            let floor = host.floor_height(xy);
            let deck = bridge.above(floor);
            if z >= deck {
                height = height.wrapping_sub(deck.wrapping_sub(floor));
            }
        }
        if height == 0 {
            host.grounded_reset();
        }
        let reach = X87Chop53::add(int(altitude), climb);
        new_z = Some(if ordering(int(bob_target), reach) == X87Ordering::Less {
            z.wrapping_add(bob_target.wrapping_sub(altitude))
        } else {
            X87Chop53::ftol_i32_low_masked(X87Chop53::add(int(z), climb))
        });
    } else if altitude > bob_target {
        let floor = X87Chop53::sub(int(altitude), climb);
        let mut next = if ordering(int(bob_target), floor) != X87Ordering::Greater {
            X87Chop53::ftol_i32_low_masked(X87Chop53::sub(int(z), climb))
        } else {
            z.wrapping_add(bob_target.wrapping_sub(altitude))
        };
        if next <= ground {
            next = ground;
        }
        if altitude <= 0 {
            altitude = 0;
        }
        new_z = Some(next);
    }

    if !same_cell && (altitude < bob_target / 2 || altitude < bob_target / 4) {
        flight.current_speed_bits = 0;
    }
    if let Some(next) = new_z {
        host.set_z(next);

        if lifted {
            host.mark(false);
        }
    }

    let location = host.location();
    let frame = host.binary_frame();
    let step = int(X87Chop53::ftol_i32_low_masked(double(
        flight.current_speed_bits,
    )));
    let angle = X87Chop53::load_f64(radians_from_facing16(flight.facing.current(frame)))
        .expect("a facing word's radians are finite");
    let new_y = X87Chop53::ftol_i32_low_masked(X87Chop53::sub(
        int(location[1]),
        X87Chop53::mul(host.trig().sin_from_table(angle), step),
    ));
    let new_x = X87Chop53::ftol_i32_low_masked(X87Chop53::add(
        X87Chop53::mul(host.trig().cos_from_table(angle), step),
        int(location[0]),
    ));
    host.set_location([new_x, new_y, location[2]]);

    if !host.piggyback_active() {
        let hold_facing = (host.owner_kind() == FlightOwnerKind::Infantry
            && phase == STATE_HOLD
            && host.has_target())
        .then(|| host.hold_target_facing())
        .flatten();
        match hold_facing {
            Some(toward_target) => {
                flight.facing.snap(toward_target, frame);
            }

            None if host.smooth_facing() && phase == STATE_GROUND => {}
            None => host.snap_body_facing(flight.facing.current(frame)),
        }
    }
    if lifted {
        host.mark(true);
    } else {
        host.replace_marked_byte(saved_marked);
    }
}

pub(crate) fn state3_translate(
    runtime: &mut JumpjetRuntime,
    host: &mut impl JumpjetFlightHost,
) -> i32 {
    let params = runtime.params;
    let destination = [
        runtime.destination.x,
        runtime.destination.y,
        runtime.destination.z,
    ];
    let mut state = STATE_TRANSLATE;
    let frame = host.binary_frame();
    let location = host.location();
    let tracker_cell = host.cell_of([location[0], location[1]]);
    if tracker_cell != host.tracker_cell() {
        host.tracker_update(tracker_cell);
    }

    if replan_landing_on_approach(runtime, tracker_cell, host) {
        return STATE_TRANSLATE;
    }

    runtime
        .flight
        .facing
        .set(desired_facing(destination, location), frame);

    let difference = runtime
        .flight
        .facing
        .destination()
        .wrapping_sub(runtime.flight.facing.current(frame));
    let turn_error = i32::from(round_facing16_to_8(difference));

    let distance = crate::sim::cell_kernel::native_xy_distance(
        location[0].wrapping_sub(destination[0]),
        location[1].wrapping_sub(destination[1]),
    );
    let unit_owner = host.owner_kind() == FlightOwnerKind::Unit;
    let has_target = host.has_target();

    if distance < ARRIVAL_RADIUS {
        runtime.flight.current_speed_bits = 0;
        runtime.flight.target_speed_bits = 0;
        let marked = host.replace_marked_byte(false);
        host.set_location([destination[0], destination[1], location[2]]);
        host.replace_marked_byte(marked);

        let here = host.cell_of([destination[0], destination[1]]);
        if host.piggyback_active() {
            runtime.flight.target_height = 0;
            host.piggyback_arrival(runtime);
            if !host.has_installed_jumpjet() {
                return runtime.phase;
            }
            state = STATE_DESCEND;
        } else if !has_target && !host.balloon_hover() {
            if unit_owner && host.simple_deployer() && host.type_flag_6ad() {
                if claim_or_scatter(here, runtime, host) {
                    runtime.flight.target_height = params.height;
                    let marked = host.marked();
                    host.mark(false);
                    host.replace_marked_byte(marked);
                    state = STATE_HOLD;
                }
            } else {
                runtime.flight.target_height = 0;
                state = STATE_DESCEND;
            }
            if host.has_installed_jumpjet() {
                host.arrival_notify();
            }
        } else if claim_or_scatter(here, runtime, host) {
            let marked = host.marked();
            host.mark(false);
            host.replace_marked_byte(marked);
            state = STATE_HOLD;
        }
    } else {
        let speed = params.speed;

        let at_least_one = |value: i32| {
            if ordering(int(value), double(ONE)) == X87Ordering::Less {
                ONE
            } else {
                store_double(int(value))
            }
        };
        let target_bits = if distance < speed {
            if !has_target {
                runtime.flight.target_height = params.height / 2;
            }
            store_double(int(speed / 8))
        } else if distance < speed.wrapping_mul(2) {
            if !has_target {
                runtime.flight.target_height = params.height / 2;
            }
            if turn_error > params.turn_rate {
                at_least_one(speed / 10)
            } else {
                store_double(int(speed / 4))
            }
        } else if speed
            .wrapping_mul(50)
            .checked_div(params.turn_rate)
            .is_some_and(|slow_radius| distance < slow_radius)
        {

            if !has_target {
                runtime.flight.target_height = X87Chop53::ftol_i32_low_masked(X87Chop53::mul(
                    int(params.height),
                    double(THREE_QUARTERS),
                ));
            }
            if turn_error > params.turn_rate.wrapping_mul(5) {
                at_least_one(speed / 5)
            } else {
                store_double(int(speed / 2))
            }
        } else {
            runtime.flight.target_height = params.height;
            store_double(int(speed))
        };
        runtime.flight.target_speed_bits = target_bits;
    }

    if !host.has_installed_jumpjet() {
        return runtime.phase;
    }
    if host.balloon_hover()
        || matches!(
            host.cell_land_type([runtime.destination.x, runtime.destination.y]),
            2 | 6
        )
        || (unit_owner && host.type_flag_6ad())
    {
        runtime.flight.target_height = params.height;
    }
    state
}

pub(crate) fn process(runtime: &mut JumpjetRuntime, host: &mut impl JumpjetFlightHost) -> i32 {
    let state = runtime.phase;
    if !runtime.moving
        && !(crate::sim::movement::locomotor_ready::LocomotorReadyState::Jumpjet { state })
            .is_moving_now()
    {
        return state;
    }
    let destination = [
        runtime.destination.x,
        runtime.destination.y,
        runtime.destination.z,
    ];
    let params = runtime.params;
    update_coordinates_and_altitude(state, destination, &params, &mut runtime.flight, host);
    if !host.has_installed_jumpjet() || !host.is_object_alive() {
        return runtime.phase;
    }
    runtime.phase = crash_latch(state, runtime, host);

    let destination = [
        runtime.destination.x,
        runtime.destination.y,
        runtime.destination.z,
    ];
    runtime.phase = match runtime.phase {
        STATE_GROUND => state0_ground(runtime.moving, &params, &mut runtime.flight, host),
        STATE_ASCEND => state1_ascend(runtime, host),
        STATE_HOLD => state2_hold(
            runtime.moving,
            destination,
            &params,
            &mut runtime.flight,
            host,
        ),
        STATE_TRANSLATE => state3_translate(runtime, host),
        STATE_DESCEND => state4_descend(runtime, host),
        STATE_CRASH => state5_crash(runtime, host),
        other => other,
    };
    if host.has_installed_jumpjet() {
        host.visibility_tail(runtime);
    }
    runtime.phase
}

fn crash_latch(state: i32, runtime: &mut JumpjetRuntime, host: &mut impl JumpjetFlightHost) -> i32 {
    if !host.crashing()
        || matches!(state, STATE_CRASH | STATE_CRASHED)
        || host.height_above_ground() <= 0
    {
        return state;
    }
    if host.piggyback_active() {
        let location = host.location();
        let centre = host.cell_coords(host.cell_of([location[0], location[1]]));
        if location[0] != centre[0] || location[1] != centre[1] {
            runtime.destination = crate::sim::components::DriveCoord {
                x: centre[0],
                y: centre[1],
                z: centre[2],
            };
            return state;
        }
    }
    runtime.flight.target_height = CRASH_TARGET_HEIGHT;
    host.crash_latched();
    STATE_CRASH
}

fn desired_facing(destination: [i32; 3], location: [i32; 3]) -> u16 {
    crate::util::direction_tables::facing16_between(
        [location[0], location[1]],
        [destination[0], destination[1]],
    )
}

fn step_cell(cell: (i16, i16), direction: u32) -> (i16, i16) {
    let (dx, dy) = DIRECTION_DELTAS[(direction & 7) as usize];
    (
        cell.0.wrapping_add(dx as i16),
        cell.1.wrapping_add(dy as i16),
    )
}

fn claim_or_scatter(
    cell: (i16, i16),
    runtime: &mut JumpjetRuntime,
    host: &mut impl JumpjetFlightHost,
) -> bool {
    if host.air_slot_taken_at(cell) {
        let direction = host.random_direction();
        host.set_destination_cell(step_cell(cell, direction), runtime);
        false
    } else {
        host.claim_air_slot_at(cell);
        true
    }
}

const LAND_NEARBY_MAX_RANGE: i32 = 8;

const LAND_NEARBY_MAX_CELLS: usize =
    ((2 * LAND_NEARBY_MAX_RANGE + 1) * (2 * LAND_NEARBY_MAX_RANGE + 1) - 1) as usize;

fn nearby_landing_cell(
    refused: (i16, i16),
    here: (i16, i16),
    host: &mut impl JumpjetFlightHost,
) -> Option<(i16, i16)> {
    let range = host.land_nearby_range().min(LAND_NEARBY_MAX_RANGE);
    if range <= 0 {
        return None;
    }
    let mut cells = [(0, 0, 0); LAND_NEARBY_MAX_CELLS];
    let mut count = 0;
    for dy in -range..=range {
        for dx in -range..=range {
            if (dx, dy) != (0, 0) && dx * dx + dy * dy <= range * range {
                let x = i32::from(refused.0) + dx;
                let y = i32::from(refused.1) + dy;
                let (hx, hy) = (x - i32::from(here.0), y - i32::from(here.1));
                cells[count] = (hx * hx + hy * hy, y, x);
                count += 1;
            }
        }
    }
    let cells = &mut cells[..count];
    cells.sort_unstable();
    cells.iter().find_map(|&(_, y, x)| {
        let x = i16::try_from(x).ok().filter(|x| *x >= 0)?;
        let y = i16::try_from(y).ok().filter(|y| *y >= 0)?;
        let centre = [i32::from(x) * 256 + 128, i32::from(y) * 256 + 128];
        (host.can_enter_cell((x, y)) == 0
            && !matches!(host.cell_land_type(centre), 2 | 6)
            && host.landing_cell_claimed_by((x, y)).is_none()
            && !host.air_slot_taken_at((x, y)))
        .then_some((x, y))
    })
}

fn replan_landing_on_approach(
    runtime: &mut JumpjetRuntime,
    here: (i16, i16),
    host: &mut impl JumpjetFlightHost,
) -> bool {
    if host.land_nearby_range() <= 0
        || host.binary_frame() % 8 != 0
        || host.mission_is_seven()
        || host.has_target()
    {
        return false;
    }
    let destination = [runtime.destination.x, runtime.destination.y];
    let dest_cell = host.cell_of(destination);
    let (dx, dy) = (
        i32::from(dest_cell.0) - i32::from(here.0),
        i32::from(dest_cell.1) - i32::from(here.1),
    );
    if dest_cell == here
        || dx * dx + dy * dy > 16
        || matches!(host.cell_land_type(destination), 2 | 6)
    {
        return false;
    }
    let taken = host.can_enter_cell(dest_cell) >= 2
        || host
            .landing_cell_claimed_by(dest_cell)
            .is_some_and(|other| other < host.owner_id());
    if !taken {
        return false;
    }
    match nearby_landing_cell(dest_cell, here, host) {
        Some(cell) => {
            host.set_destination_cell(cell, runtime);
            true
        }
        None => false,
    }
}

fn sub_cell_of(coord: [i32; 3]) -> i32 {
    let x = coord[0] & 0xFF;
    let y = coord[1] & 0xFF;
    if crate::sim::cell_kernel::native_xy_distance(x - 0x80, y - 0x80) < 0x3C {
        return 0;
    }
    let quadrant = i32::from(x > 0x80) | (i32::from(y > 0x80) << 1);
    if quadrant == 0 { 0 } else { quadrant + 1 }
}

pub(crate) fn state0_ground(
    moving: bool,
    params: &JumpjetFlightParams,
    flight: &mut JumpjetFlight,
    host: &mut impl JumpjetFlightHost,
) -> i32 {
    if !moving {
        return STATE_GROUND;
    }
    let frame = host.binary_frame();
    host.set_speed_fraction(ONE);

    flight.facing.snap(host.body_facing(), frame);
    flight.current_speed_bits = 0;
    flight.target_speed_bits = 0;
    flight.target_height = params.height;
    if host.tracker_cell() == (0, 0) {
        host.tracker_add();
    }

    STATE_ASCEND
}

pub(crate) fn state1_ascend(
    runtime: &mut JumpjetRuntime,
    host: &mut impl JumpjetFlightHost,
) -> i32 {
    let destination = [
        runtime.destination.x,
        runtime.destination.y,
        runtime.destination.z,
    ];
    let params = runtime.params;
    let frame = host.binary_frame();
    let location = host.location();
    let here = host.cell_of([location[0], location[1]]);
    if here != host.tracker_cell() {
        host.tracker_update(here);
    }

    let height = height_over_landing_surface(host, location);

    if height < runtime.flight.target_height {

        let gate = if host.owner_kind() == FlightOwnerKind::Unit && host.balloon_hover() {
            runtime.flight.target_height / 2
        } else {
            runtime.flight.target_height / 4
        };
        if gate < height {
            runtime.flight.target_speed_bits = store_double(int(params.speed));
            runtime
                .flight
                .facing
                .set(desired_facing(destination, location), frame);

            host.factory_contact_notify(runtime);
            if !host.has_installed_jumpjet() {
                return runtime.phase;
            }

            let destination = [runtime.destination.x, runtime.destination.y];
            let dest_cell = host.cell_of(destination);
            if here == dest_cell && !host.balloon_hover() {

                runtime.flight.target_height = host.height_above_ground();
                let marked = host.marked();
                host.mark(false);
                host.replace_marked_byte(marked);
                return STATE_TRANSLATE;
            }
        }
        return STATE_ASCEND;
    }

    let claimed = claim_or_scatter(here, runtime, host);
    if !host.has_installed_jumpjet() {
        return runtime.phase;
    }

    let marked = host.marked();
    host.mark(false);
    host.replace_marked_byte(marked);
    if claimed { STATE_HOLD } else { STATE_TRANSLATE }
}

pub(crate) fn state2_hold(
    moving: bool,
    destination: [i32; 3],
    params: &JumpjetFlightParams,
    flight: &mut JumpjetFlight,
    host: &mut impl JumpjetFlightHost,
) -> i32 {
    if !moving {
        return STATE_HOLD;
    }
    let frame = host.binary_frame();
    let location = host.location();
    let here = host.cell_of([location[0], location[1]]);

    if destination[0] != location[0] || destination[1] != location[1] {
        flight
            .facing
            .set(desired_facing(destination, location), frame);

        if host.air_slot_empty_at(here) {
            let cached = host.tracker_cell();
            if host.holds_air_slot_at(cached) {
                host.release_air_slot_at(cached);
            }
        }
        host.release_air_slot_at(here);
        let marked = host.marked();
        host.mark(false);
        host.replace_marked_byte(marked);
        return STATE_TRANSLATE;
    }

    if host.has_target() {
        return STATE_HOLD;
    }
    let deployer = host.owner_kind() == FlightOwnerKind::Unit
        && host.simple_deployer()
        && !host.piggyback_active();
    if deployer {

        if host.type_flag_6ad() && !host.deploy_latched() {
            flight.target_height = params.height;
            let marked = host.marked();
            host.mark(false);
            host.replace_marked_byte(marked);
            host.arrival_notify();
            return STATE_HOLD;
        }
    } else if host.balloon_hover() {
        let marked = host.marked();
        host.mark(false);
        host.replace_marked_byte(marked);
        host.arrival_notify();
        return STATE_HOLD;
    }
    if host.holds_air_slot_at(here) {
        host.release_air_slot_at(here);
    }
    host.arrival_notify();
    STATE_DESCEND
}

pub(crate) fn state4_descend(
    runtime: &mut JumpjetRuntime,
    host: &mut impl JumpjetFlightHost,
) -> i32 {
    let params = runtime.params;
    let destination = [
        runtime.destination.x,
        runtime.destination.y,
        runtime.destination.z,
    ];
    let frame = host.binary_frame();
    let location = host.location();
    let here = host.cell_of([location[0], location[1]]);
    let dest_cell = host.cell_of([destination[0], destination[1]]);

    if !host.piggyback_active() {
        let mission_seven = host.mission_is_seven();

        if matches!(host.cell_land_type([destination[0], destination[1]]), 2 | 6) && !mission_seven
        {
            let claimed = claim_or_scatter(here, runtime, host);
            if !host.has_installed_jumpjet() {
                return runtime.phase;
            }
            let marked = host.marked();
            host.mark(false);
            host.replace_marked_byte(marked);
            if !claimed {
                return STATE_TRANSLATE;
            }
            runtime.flight.target_height = params.height;
            return STATE_HOLD;
        }

        let answer = host.can_enter_cell(dest_cell);
        let sub_cell = sub_cell_of(destination);
        let bridge = host.cell_high_bridge_at(dest_cell);

        let sub_free = sub_cell > 1 && host.sub_cell_free(dest_cell, sub_cell, bridge);
        let admitted = sub_free
            || runtime.landing_latched
            || (host.owner_kind() == FlightOwnerKind::Unit && sub_cell == 0);
        if !mission_seven {
            let refused =
                !admitted || (!bridge && (answer > 2 || (answer == 2 && !runtime.landing_latched)));
            if refused {

                if let Some(cell) = nearby_landing_cell(dest_cell, here, host) {
                    host.set_destination_cell(cell, runtime);
                    if !host.has_installed_jumpjet() {
                        return runtime.phase;
                    }

                    let marked = host.marked();
                    host.mark(false);
                    host.replace_marked_byte(marked);
                    return STATE_TRANSLATE;
                }
                return host.stop_moving(runtime);
            }
            if !runtime.landing_latched {
                runtime.landing_latched = true;
                host.begin_landing(destination);
            }
        }
    }

    if host.owner_kind() == FlightOwnerKind::Unit
        && host.simple_deployer()
        && !host.piggyback_active()
        && let Some(deploy) = host.deploy_facing()
        && runtime.flight.facing.current(frame) != deploy
    {
        runtime.flight.facing.set(deploy, frame);
    }
    runtime.flight.target_height = 0;

    let height = height_over_landing_surface(host, location);
    if height != 0 {
        return STATE_DESCEND;
    }

    host.set_speed_fraction(0);
    host.mark(false);
    if !host.piggyback_active() {
        host.set_location(destination);
    }
    host.mark(true);
    runtime.destination = JumpjetRuntime::NULL;
    runtime.moving = false;
    if !host.touchdown(runtime) {
        return runtime.phase;
    }
    runtime.phase = STATE_GROUND;
    host.finish_touchdown(runtime);
    runtime.landing_latched = false;
    runtime.phase
}

fn height_over_landing_surface(host: &impl JumpjetFlightHost, location: [i32; 3]) -> i32 {
    let mut height = host.height_above_ground();
    let xy = [location[0], location[1]];
    if !host.on_bridge() && let Some(bridge) = host.high_bridge_deck(xy) {
        let rise = match bridge {
            JumpjetBridgeDeck::Fixed(deck) => deck.wrapping_sub(host.floor_height(xy)),
            JumpjetBridgeDeck::Legacy => BRIDGE_DECK_HEIGHT_LEPTONS,
        };
        if height >= rise {
            height = height.wrapping_sub(rise);
        }
    }
    height
}

pub(crate) fn state5_crash(runtime: &mut JumpjetRuntime, host: &mut impl JumpjetFlightHost) -> i32 {
    let frame = host.binary_frame();
    let [x, y, old_z] = host.location();
    let new_z = X87Chop53::ftol_i32_low_masked(X87Chop53::sub(
        int(old_z),
        single(runtime.params.crash_bits),
    ));
    if host.piggyback_active() {
        runtime.flight.current_speed_bits = 0;
        runtime.flight.target_speed_bits = 0;
        runtime.params.crash_bits = X87Chop53::store_f32_masked_chop(X87Chop53::add(
            single(runtime.params.crash_bits),
            single(ONE_F32),
        ))
        .bits();
    } else {
        let spin = runtime
            .flight
            .facing
            .current(frame)
            .wrapping_add(CRASH_SPIN);
        runtime.flight.facing.set(spin, frame);
    }

    let floor = host.floor_height([x, y]);
    let crossed_deck = host.high_bridge_deck([x, y]).is_some_and(|bridge| {
        let deck = bridge.above(floor);
        old_z >= deck && new_z < deck
    });
    let here = host.cell_of([x, y]);
    if host.in_bounds(here) {
        host.crash_relocate([x, y, new_z]);
    }

    let mut crash = false;
    if (host.height_above_ground() <= 0 || crossed_deck) && host.dropped() {
        let evaluated = !host.crush_below(runtime);
        if !host.has_installed_jumpjet() {
            return runtime.phase;
        }
        if evaluated {
            let location = host.location();
            let xy = [location[0], location[1]];
            let cell = host.cell_of(xy);
            let land = host.cell_land_type(xy);
            let water = land == LAND_WATER && !crossed_deck;
            let beach = land == LAND_BEACH && !crossed_deck;
            let mut answer = host.can_enter_cell(cell);

            if host.owner_kind() == FlightOwnerKind::Aircraft && !host.wheel_clear(cell) {
                answer = 7;
            }
            let landable = (!host.jumpjet_type() || host.wheel_clear(cell)) && answer == 0;
            if landable {
                if host.holds_air_slot_at(cell) {
                    host.release_air_slot_at(cell);
                }
                runtime.phase = STATE_DESCEND;
                host.null_destination(runtime);
            } else if water && !beach {
                host.sink(runtime);
            } else {
                crash = true;
            }
        } else {
            crash = true;
        }
        if !host.has_installed_jumpjet() {
            return runtime.phase;
        }
        if crossed_deck {
            if evaluated {
                host.set_on_bridge();
            }
        } else if host.height_above_ground() > 0 && (!host.piggyback_active() || crash) {
            host.clear_drop_credit();
        }
    }

    if (host.height_above_ground() > 0 && !crossed_deck) || (host.piggyback_active() && !crash) {
        return runtime.phase;
    }
    if host.holds_air_slot_at(here) {
        host.release_air_slot_at(here);
    }
    runtime.flight.target_speed_bits = 0;
    host.crash_impact();
    STATE_CRASHED
}

pub(crate) fn cell_top_height(
    centre_ground: i32,
    first_building_height: Option<i32>,
    any_techno: bool,
) -> i32 {
    match first_building_height {
        Some(height) => centre_ground.wrapping_add(height),
        None if any_techno => centre_ground.wrapping_add(CELL_OBJECT_LIFT),
        None => centre_ground,
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::jumpjet_movement::{JumpjetOrderHost, JumpjetRuntime};
    use crate::util::fixed_math::SimFixed;
    use serde_json::{Value, json};

    struct FixtureHost<'a> {
        frame: u32,
        trig: &'a TrigTable,
        kind: FlightOwnerKind,
        location: [i32; 3],
        balloon_hover: bool,
        has_target: bool,
        fractions: Vec<u64>,
        events: Vec<&'static str>,

        tops: Vec<((i16, i16), i32)>,

        bridges: Vec<(i16, i16)>,
        piggyback: bool,
        simple_deployer: bool,
        deploy_to_land: bool,

        destination_land_type: u8,

        body_facing: u16,

        taken_slots: Vec<(i16, i16)>,

        held_slot: Option<(i16, i16)>,

        scatter_direction: u32,

        can_enter: i32,

        landing_latched: bool,
    }

    impl FixtureHost<'_> {
        fn cell_terrain(xy: [i32; 2]) -> (u8, u8) {
            if (native_cell(xy[0]), native_cell(xy[1])) == (9, 10) {
                (2, 1)
            } else {
                (0, 0)
            }
        }
    }

    impl JumpjetFlightHost for FixtureHost<'_> {

        fn is_object_alive(&self) -> bool {
            true
        }
        fn has_installed_jumpjet(&self) -> bool {
            true
        }
        fn visibility_tail(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn marked(&self) -> bool {
            true
        }
        fn replace_marked_byte(&mut self, _marked: bool) -> bool {
            true
        }
        fn tracker_cell(&self) -> (i16, i16) {
            (0, 0)
        }
        fn tracker_add(&mut self) {}
        fn tracker_update(&mut self, _cell: (i16, i16)) {}
        fn finish_touchdown(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn binary_frame(&self) -> u32 {
            self.frame
        }
        fn trig(&self) -> &TrigTable {
            self.trig
        }
        fn owner_kind(&self) -> FlightOwnerKind {
            self.kind
        }
        fn location(&self) -> [i32; 3] {
            self.location
        }
        fn set_location(&mut self, coord: [i32; 3]) {
            self.location = coord;
        }
        fn set_z(&mut self, z: i32) {
            self.location[2] = z;
        }
        fn height_above_ground(&self) -> i32 {
            self.location[2]
                - JumpjetFlightHost::floor_height(self, [self.location[0], self.location[1]])
        }
        fn on_bridge(&self) -> bool {
            false
        }
        fn grounded_reset(&mut self) {
            self.events.push("grounded_reset");
        }
        fn floor_height(&self, xy: [i32; 2]) -> i32 {
            let (level, slope) = Self::cell_terrain(xy);
            crate::util::lepton::ground_height_leptons(level, slope, xy[0], xy[1])
                .expect("fixture slope is supported")
        }
        fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
            self.bridges
                .contains(&(native_cell(xy[0]), native_cell(xy[1])))
        }
        fn cell_top_height(&self, xy: [i32; 2]) -> i32 {
            let cell = (native_cell(xy[0]), native_cell(xy[1]));
            if let Some(&(_, top)) = self.tops.iter().find(|(key, _)| *key == cell) {
                return top;
            }
            let (level, slope) = Self::cell_terrain(xy);
            let centre = crate::util::lepton::ground_height_leptons(level, slope, 128, 128)
                .expect("fixture slope is supported");
            cell_top_height(centre, None, false)
        }
        fn cell_land_type(&self, xy: [i32; 2]) -> u8 {
            if (native_cell(xy[0]), native_cell(xy[1])) == (10, 10) {
                self.destination_land_type
            } else {
                0
            }
        }
        fn balloon_hover(&self) -> bool {
            self.balloon_hover
        }
        fn has_target(&self) -> bool {
            self.has_target
        }
        fn piggyback_active(&self) -> bool {
            self.piggyback
        }
        fn piggyback_arrival(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn simple_deployer(&self) -> bool {
            self.simple_deployer
        }
        fn type_flag_6ad(&self) -> bool {
            self.deploy_to_land
        }
        fn set_speed_fraction(&mut self, fraction_bits: u64) {
            self.fractions.push(fraction_bits);
        }
        fn arrival_notify(&mut self) {
            self.events.push("mission_notify");
        }
        fn snap_body_facing(&mut self, facing: u16) {
            self.body_facing = facing;
        }
        fn hold_target_facing(&self) -> Option<u16> {
            None
        }
        fn cell_of(&self, xy: [i32; 2]) -> (i16, i16) {
            (native_cell(xy[0]), native_cell(xy[1]))
        }
        fn body_facing(&self) -> u16 {
            self.body_facing
        }
        fn random_direction(&mut self) -> u32 {
            self.scatter_direction
        }
        fn air_slot_taken_at(&mut self, cell: (i16, i16)) -> bool {
            self.events.push("slot_query");
            self.taken_slots.contains(&cell)
        }
        fn holds_air_slot_at(&self, cell: (i16, i16)) -> bool {
            self.held_slot == Some(cell)
        }
        fn air_slot_empty_at(&self, cell: (i16, i16)) -> bool {
            self.held_slot != Some(cell) && !self.taken_slots.contains(&cell)
        }
        fn claim_air_slot_at(&mut self, cell: (i16, i16)) {
            self.events.push("slot_claim");
            self.held_slot = Some(cell);
        }
        fn release_air_slot_at(&mut self, cell: (i16, i16)) {
            self.events.push("slot_release");
            if self.held_slot == Some(cell) {
                self.held_slot = None;
            }
        }
        fn set_destination_cell(&mut self, _cell: (i16, i16), _runtime: &mut JumpjetRuntime) {
            self.events.push("set_destination");
        }
        fn can_enter_cell(&self, _cell: (i16, i16)) -> i32 {
            self.can_enter
        }
        fn sub_cell_free(&self, _cell: (i16, i16), _sub_cell: i32, _bridge: bool) -> bool {
            true
        }
        fn mission_is_seven(&self) -> bool {
            false
        }
        fn stop_moving(&mut self, _runtime: &mut JumpjetRuntime) -> i32 {
            self.events.push("stop_moving");
            STATE_ASCEND
        }
        fn factory_contact_notify(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn cell_high_bridge_at(&self, cell: (i16, i16)) -> bool {
            self.bridges.contains(&cell)
        }
        fn begin_landing(&mut self, _destination: [i32; 3]) {
            self.events.push("begin_landing");
            self.landing_latched = true;
        }
        fn deploy_latched(&self) -> bool {
            false
        }
        fn deploy_facing(&self) -> Option<u16> {
            None
        }
        fn touchdown(&mut self, _runtime: &mut JumpjetRuntime) -> bool {
            self.events.push("touchdown");
            self.held_slot = None;
            true
        }
        fn crashing(&self) -> bool {
            false
        }
        fn in_bounds(&self, _cell: (i16, i16)) -> bool {
            true
        }
        fn crash_relocate(&mut self, coord: [i32; 3]) {
            self.events.push("crash_relocate");
            self.location = coord;
        }

        fn mark(&mut self, _put: bool) {}
        fn crash_impact(&mut self) {
            self.events.push("crash_impact");
        }
        fn crash_latched(&mut self) {}

        fn cell_coords(&self, cell: (i16, i16)) -> [i32; 3] {
            let xy = [i32::from(cell.0) * 256 + 128, i32::from(cell.1) * 256 + 128];
            [xy[0], xy[1], self.floor_height(xy)]
        }
        fn dropped(&self) -> bool {
            false
        }
        fn crush_below(&mut self, _runtime: &mut JumpjetRuntime) -> bool {
            false
        }
        fn jumpjet_type(&self) -> bool {
            false
        }
        fn wheel_clear(&self, _cell: (i16, i16)) -> bool {
            true
        }
        fn sink(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn null_destination(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn clear_drop_credit(&mut self) {}
        fn set_on_bridge(&mut self) {}
    }

    fn int(value: &Value) -> i64 {
        value.as_i64().expect("integer field")
    }

    struct StatesHost<'a> {
        frame: u32,
        trig: &'a TrigTable,
        kind: FlightOwnerKind,
        location: [i32; 3],
        balloon_hover: bool,
        has_target: bool,
        piggyback: bool,
        simple_deployer: bool,
        deploy_to_land: bool,
        body_facing: u16,

        terrain: Vec<(i16, (u8, u8))>,

        land_types: Vec<(i16, u8)>,

        can_enter: Vec<(i16, i32)>,

        slots: Vec<((i16, i16), u64)>,
        owner: u64,

        scatter_direction: u32,
        scatter_to: Option<(i16, i16)>,
        stop_requested: bool,

        fnpc_answers: Vec<Option<(i16, i16)>>,
        fnpc_default: (i16, i16),
        fnpc_calls: usize,

        nav_com: Option<(i16, i16)>,
        landing_latched: bool,
        touched_down: bool,

        slot_events: Vec<Value>,

        crashing: bool,

        map_size: (i32, i32),

        impact_events: Vec<Value>,
    }

    impl StatesHost<'_> {
        fn cell_terrain(&self, cell: (i16, i16)) -> (u8, u8) {
            if cell.1 != 10 {
                return (0, 0);
            }
            self.terrain
                .iter()
                .find(|(x, _)| *x == cell.0)
                .map_or((0, 0), |(_, levels)| *levels)
        }

        fn next_fnpc(&mut self) -> Option<(i16, i16)> {
            let answer = self
                .fnpc_answers
                .get(
                    self.fnpc_calls
                        .min(self.fnpc_answers.len().saturating_sub(1)),
                )
                .copied()
                .flatten()
                .unwrap_or(self.fnpc_default);
            self.fnpc_calls += 1;
            Some(answer)
        }

        fn order_runtime(
            params: &JumpjetFlightParams,
            flight: JumpjetFlight,
            state: i32,
            moving: bool,
            destination: [i32; 3],
            landing_latched: bool,
        ) -> JumpjetRuntime {
            JumpjetRuntime {
                destination: DriveCoord {
                    x: destination[0],
                    y: destination[1],
                    z: destination[2],
                },
                moving,
                phase: state,
                params: *params,
                flight,
                landing_latched,
            }
        }
    }

    impl JumpjetOrderHost for StatesHost<'_> {
        fn withdraw_landing(&mut self, _destination: DriveCoord) {}
        fn owner_kind(&self) -> FlightOwnerKind {
            self.kind
        }
        fn balloon_hover(&self) -> bool {
            self.balloon_hover
        }
        fn mission_is_enter(&self) -> bool {
            false
        }
        fn location(&self) -> DriveCoord {
            DriveCoord {
                x: self.location[0],
                y: self.location[1],
                z: self.location[2],
            }
        }
        fn stop_search(&mut self, _seed: (i16, i16)) -> Option<(i16, i16)> {
            self.next_fnpc()
        }
        fn move_search(
            &mut self,
            _seed: (i16, i16),
            _alt: bool,
            _allow_bridge: bool,
        ) -> Option<(i16, i16)> {
            self.next_fnpc()
        }
        fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2] {
            let cell = (native_cell(xy[0]), native_cell(xy[1]));
            [i32::from(cell.0) * 256 + 128, i32::from(cell.1) * 256 + 128]
        }
        fn floor_height(&self, xy: [i32; 2]) -> i32 {
            JumpjetFlightHost::floor_height(self, xy)
        }
        fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
            JumpjetFlightHost::cell_high_bridge(self, xy)
        }
        fn infantry_destination(&mut self, _centre: DriveCoord) -> Option<DriveCoord> {
            unreachable!("the corpora fly Unit owners")
        }
        fn set_nav_com(&mut self, destination: DriveCoord) {
            self.nav_com = Some((native_cell(destination.x), native_cell(destination.y)));
        }
    }

    impl JumpjetFlightHost for StatesHost<'_> {

        fn is_object_alive(&self) -> bool {
            true
        }
        fn has_installed_jumpjet(&self) -> bool {
            true
        }
        fn visibility_tail(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn marked(&self) -> bool {
            true
        }
        fn replace_marked_byte(&mut self, _marked: bool) -> bool {
            true
        }
        fn tracker_cell(&self) -> (i16, i16) {
            (0, 0)
        }
        fn tracker_add(&mut self) {}
        fn tracker_update(&mut self, _cell: (i16, i16)) {}
        fn finish_touchdown(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn binary_frame(&self) -> u32 {
            self.frame
        }
        fn trig(&self) -> &TrigTable {
            self.trig
        }
        fn owner_kind(&self) -> FlightOwnerKind {
            self.kind
        }
        fn location(&self) -> [i32; 3] {
            self.location
        }
        fn set_location(&mut self, coord: [i32; 3]) {
            self.location = coord;
        }
        fn set_z(&mut self, z: i32) {
            self.location[2] = z;
        }
        fn height_above_ground(&self) -> i32 {
            self.location[2]
                - JumpjetFlightHost::floor_height(self, [self.location[0], self.location[1]])
        }
        fn on_bridge(&self) -> bool {
            false
        }
        fn grounded_reset(&mut self) {}
        fn floor_height(&self, xy: [i32; 2]) -> i32 {
            let (level, slope) = self.cell_terrain((native_cell(xy[0]), native_cell(xy[1])));
            crate::util::lepton::ground_height_leptons(level, slope, xy[0], xy[1])
                .expect("fixture slope is supported")
        }
        fn cell_high_bridge(&self, _xy: [i32; 2]) -> bool {
            false
        }
        fn cell_top_height(&self, xy: [i32; 2]) -> i32 {
            let (level, slope) = self.cell_terrain((native_cell(xy[0]), native_cell(xy[1])));
            let centre = crate::util::lepton::ground_height_leptons(level, slope, 128, 128)
                .expect("fixture slope is supported");
            cell_top_height(centre, None, false)
        }
        fn cell_land_type(&self, xy: [i32; 2]) -> u8 {
            let cell = (native_cell(xy[0]), native_cell(xy[1]));
            if cell.1 != 10 {
                return 0;
            }
            self.land_types
                .iter()
                .find(|(x, _)| *x == cell.0)
                .map_or(0, |(_, land)| *land)
        }
        fn balloon_hover(&self) -> bool {
            self.balloon_hover
        }
        fn has_target(&self) -> bool {
            self.has_target
        }
        fn piggyback_active(&self) -> bool {
            self.piggyback
        }
        fn piggyback_arrival(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn simple_deployer(&self) -> bool {
            self.simple_deployer
        }
        fn type_flag_6ad(&self) -> bool {
            self.deploy_to_land
        }
        fn set_speed_fraction(&mut self, _fraction_bits: u64) {}
        fn arrival_notify(&mut self) {}
        fn snap_body_facing(&mut self, facing: u16) {
            self.body_facing = facing;
        }
        fn hold_target_facing(&self) -> Option<u16> {
            None
        }
        fn cell_of(&self, xy: [i32; 2]) -> (i16, i16) {
            (native_cell(xy[0]), native_cell(xy[1]))
        }
        fn body_facing(&self) -> u16 {
            self.body_facing
        }
        fn random_direction(&mut self) -> u32 {
            self.scatter_direction
        }
        fn air_slot_taken_at(&mut self, cell: (i16, i16)) -> bool {
            let taken = self
                .slots
                .iter()
                .any(|(at, held)| *at == cell && *held != self.owner);
            self.slot_events
                .push(json!(["query", cell.0, cell.1, taken]));
            taken
        }
        fn holds_air_slot_at(&self, cell: (i16, i16)) -> bool {
            self.slots
                .iter()
                .any(|(at, held)| *at == cell && *held == self.owner)
        }
        fn air_slot_empty_at(&self, cell: (i16, i16)) -> bool {
            !self.slots.iter().any(|(at, _)| *at == cell)
        }
        fn claim_air_slot_at(&mut self, cell: (i16, i16)) {
            self.slot_events.push(json!(["claim", cell.0, cell.1]));
            if !self.slots.iter().any(|(at, _)| *at == cell) {
                self.slots.push((cell, self.owner));
            }
        }
        fn release_air_slot_at(&mut self, cell: (i16, i16)) {
            self.slot_events.push(json!(["release", cell.0, cell.1]));
            self.slots.retain(|(at, _)| *at != cell);
        }
        fn set_destination_cell(&mut self, cell: (i16, i16), _runtime: &mut JumpjetRuntime) {
            self.scatter_to = Some(cell);
        }
        fn can_enter_cell(&self, cell: (i16, i16)) -> i32 {
            if cell.1 != 10 {
                return 0;
            }
            self.can_enter
                .iter()
                .find(|(x, _)| *x == cell.0)
                .map_or(0, |(_, answer)| *answer)
        }
        fn sub_cell_free(&self, _cell: (i16, i16), _sub_cell: i32, _bridge: bool) -> bool {
            true
        }
        fn mission_is_seven(&self) -> bool {
            false
        }
        fn stop_moving(&mut self, _runtime: &mut JumpjetRuntime) -> i32 {

            self.stop_requested = true;
            STATE_DESCEND
        }
        fn factory_contact_notify(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn cell_high_bridge_at(&self, _cell: (i16, i16)) -> bool {
            false
        }
        fn begin_landing(&mut self, _destination: [i32; 3]) {
            self.landing_latched = true;
        }
        fn deploy_latched(&self) -> bool {
            false
        }
        fn deploy_facing(&self) -> Option<u16> {
            None
        }
        fn touchdown(&mut self, _runtime: &mut JumpjetRuntime) -> bool {
            self.touched_down = true;

            let here = self.cell_of([self.location[0], self.location[1]]);
            if self.holds_air_slot_at(here) {
                self.release_air_slot_at(here);
            }
            self.landing_latched = false;
            true
        }
        fn crashing(&self) -> bool {
            self.crashing
        }
        fn in_bounds(&self, cell: (i16, i16)) -> bool {
            crate::map::playfield::size_diamond_contains(self.map_size.0, self.map_size.1, cell)
        }
        fn crash_relocate(&mut self, coord: [i32; 3]) {
            self.impact_events.push(json!("layer_remove"));
            self.location = coord;
        }

        fn mark(&mut self, _put: bool) {}
        fn crash_impact(&mut self) {
            self.impact_events.push(json!("bucket_remove"));
            self.impact_events.push(json!([0x117C, 0]));
        }
        fn crash_latched(&mut self) {}

        fn cell_coords(&self, cell: (i16, i16)) -> [i32; 3] {
            let xy = [i32::from(cell.0) * 256 + 128, i32::from(cell.1) * 256 + 128];
            [xy[0], xy[1], JumpjetFlightHost::floor_height(self, xy)]
        }
        fn dropped(&self) -> bool {
            false
        }
        fn crush_below(&mut self, _runtime: &mut JumpjetRuntime) -> bool {
            false
        }
        fn jumpjet_type(&self) -> bool {
            false
        }
        fn wheel_clear(&self, _cell: (i16, i16)) -> bool {
            true
        }
        fn sink(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn null_destination(&mut self, _runtime: &mut JumpjetRuntime) {}
        fn clear_drop_credit(&mut self) {}
        fn set_on_bridge(&mut self) {}
    }

    fn edge_host(
        trig: &'static TrigTable,
        tops: Vec<((i16, i16), i32)>,
        bridges: Vec<(i16, i16)>,
    ) -> FixtureHost<'static> {
        FixtureHost {
            frame: 10,
            trig,
            kind: FlightOwnerKind::Unit,

            location: [3 * 256 + 128, 3 * 256 + 128, 500],
            balloon_hover: false,
            has_target: false,
            fractions: Vec::new(),
            events: Vec::new(),
            tops,
            bridges,
            piggyback: false,
            simple_deployer: false,
            deploy_to_land: false,
            destination_land_type: 0,
            body_facing: 0,
            taken_slots: Vec::new(),
            held_slot: None,
            scatter_direction: 0,
            can_enter: 0,
            landing_latched: false,
        }
    }

    fn eastbound_flight(speed: f64) -> JumpjetFlight {
        let mut flight = JumpjetFlight::linked(&JumpjetFlightParams::default());
        flight.facing.snap(0x4000, 0);
        flight.current_speed_bits = speed.to_bits();
        flight
    }

    #[test]
    fn a_bridge_ahead_raises_the_current_reference_sample() {
        let trig = TrigTable::embedded();
        let host = edge_host(trig, Vec::new(), vec![(4, 3)]);
        let location = host.location;
        assert_eq!(
            reference_height(&eastbound_flight(4.0), &host, location),
            BRIDGE_DECK_HEIGHT_LEPTONS / 2
        );

        assert_eq!(reference_height(&eastbound_flight(0.0), &host, location), 0);
    }

    #[test]
    fn a_higher_cell_ahead_sets_the_reference() {
        let trig = TrigTable::embedded();
        let host = edge_host(trig, vec![((4, 3), 300)], Vec::new());
        let location = host.location;
        assert_eq!(
            reference_height(&eastbound_flight(4.0), &host, location),
            300
        );

        let host = edge_host(trig, vec![((3, 3), 300), ((4, 3), 100)], Vec::new());
        assert_eq!(
            reference_height(&eastbound_flight(4.0), &host, location),
            200
        );
    }

    #[test]
    fn cell_top_height_prefers_a_building_over_the_object_lift() {
        assert_eq!(cell_top_height(10, Some(208), true), 218);
        assert_eq!(cell_top_height(10, None, true), 95);
        assert_eq!(cell_top_height(10, None, false), 10);
    }

    #[test]
    fn a_left_turn_reads_as_a_larger_error_than_the_same_right_turn() {
        let error = crate::util::direction_tables::round_facing16_to_8;
        assert_eq!(error(0x4000), 64);
        assert_eq!(error(0xC000), 192);
        assert_eq!(error(0xFFFF), 0);
    }
}
