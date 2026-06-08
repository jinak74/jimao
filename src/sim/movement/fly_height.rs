use super::air_movement::{FlySpeedFacts, MIN_CREEP_SPEED, fly_may_slow};
#[cfg(any(test, feature = "test-support"))]
use super::locomotor::AirMovePhase;
use crate::sim::components::DriveCoord;
#[cfg(any(test, feature = "test-support"))]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X, X87Ordering, X87Value};

const FLY_SPEED_RAMP_STEP: NativeF64Bits = NativeF64Bits::from_bits(0x3fb9_9999_9999_999a);

const FLY_CRAWL_SPEED: NativeF64Bits = FLY_SPEED_RAMP_STEP;

pub(crate) const ARRIVAL_STOP: i32 = 0x80;
const ARRIVAL_HALF: i32 = 0x200;
pub(crate) const ARRIVAL_THREE_QUARTERS: i32 = 0x300;
const HALF_SPEED: NativeF64Bits = NativeF64Bits::HALF;
const THREE_QUARTER_SPEED: NativeF64Bits = NativeF64Bits::from_bits(0x3fe8_0000_0000_0000);

fn speed_value(bits: NativeF64Bits) -> X87Value {
    X::load_f64(bits).expect("constructor-owned Fly speed is finite")
}

fn stored_speed(value: X87Value) -> u64 {
    X::store_f64(value).expect("bounded Fly speed store").bits()
}

const fn speed_is_zero(bits: u64) -> bool {
    bits & 0x7fff_ffff_ffff_ffff == 0
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FlyRuntime {
    target_height: i32,
    taking_off: bool,
    landing: bool,

    destination: [i32; 3],

    #[serde(default)]
    cruise_mode: bool,

    #[serde(default)]
    moving: bool,

    #[serde(default)]
    landing_effect_latched: bool,

    #[serde(default)]
    airport_bound: bool,

    #[serde(default)]
    fall_counter: i32,

    #[serde(default)]
    spinning: bool,

    #[serde(default)]
    spin_rate: i32,

    #[serde(default)]
    target_speed_bits: u64,

    #[serde(default)]
    current_speed_bits: u64,
}

impl FlyRuntime {

    pub(crate) const fn target_speed(&self) -> NativeF64Bits {
        NativeF64Bits::from_bits(self.target_speed_bits)
    }

    pub(crate) const fn current_speed(&self) -> NativeF64Bits {
        NativeF64Bits::from_bits(self.current_speed_bits)
    }

    pub(crate) fn target_speed_is_zero(&self) -> bool {
        speed_is_zero(self.target_speed_bits)
    }

    pub(crate) fn current_speed_is_positive(&self) -> bool {
        X::compare(speed_value(self.current_speed()), X::load_i32(0)) == X87Ordering::Greater
    }

    pub(crate) fn current_speed_below_landing_threshold(&self) -> bool {
        X::compare(
            speed_value(self.current_speed()),
            speed_value(MIN_CREEP_SPEED),
        ) == X87Ordering::Less
    }

    pub(crate) fn ramp_speed(&mut self) {
        let target = speed_value(self.target_speed());
        let current = speed_value(self.current_speed());
        match X::compare(current, target) {
            X87Ordering::Less => {
                let next = X::add(current, speed_value(FLY_SPEED_RAMP_STEP));
                self.current_speed_bits = if X::compare(next, target) == X87Ordering::Less {
                    stored_speed(next)
                } else {
                    self.target_speed_bits
                };
            }
            X87Ordering::Greater => {
                let next = X::sub(current, speed_value(FLY_SPEED_RAMP_STEP));
                self.current_speed_bits = if X::compare(next, target) == X87Ordering::Greater {
                    stored_speed(next)
                } else {
                    self.target_speed_bits
                };
            }
            X87Ordering::Equal => {}
        }
    }

    pub(crate) fn write_target_speed(&mut self, facts: &FlySpeedFacts) {
        let taking_off = self.taking_off;
        if facts.health <= 0
            || self.landing
            || (taking_off && facts.height < self.target_height / 2)
            || self.destination() == (DriveCoord { x: 0, y: 0, z: 0 })
        {
            return;
        }
        if !fly_may_slow(self.landing, self.cruise_mode, &facts.slow) {
            self.target_speed_bits = NativeF64Bits::ONE.bits();
            return;
        }
        if facts.hunter_seeker {
            self.target_speed_bits = if !taking_off && facts.target {
                NativeF64Bits::ONE.bits()
            } else {
                NativeF64Bits::POSITIVE_ZERO.bits()
            };
            return;
        }
        let distance = X::load_i32(facts.distance);
        let one = speed_value(NativeF64Bits::ONE);

        let ratio = if facts.slowdown_distance == 0 {
            one
        } else {
            X::div(distance, X::load_i32(facts.slowdown_distance)).unwrap()
        };
        let ratio = if X::compare(one, ratio) == X87Ordering::Less {
            one
        } else {
            ratio
        };
        self.target_speed_bits = stored_speed(ratio);
        if X::compare(ratio, speed_value(FLY_CRAWL_SPEED)) == X87Ordering::Less {
            if facts.distance > 0x55 {
                self.target_speed_bits = FLY_CRAWL_SPEED.bits();
            } else {
                self.current_speed_bits = stored_speed(X::mul(
                    speed_value(self.current_speed()),
                    speed_value(HALF_SPEED),
                ));
                self.target_speed_bits = NativeF64Bits::POSITIVE_ZERO.bits();
            }
        }
        if X::compare(distance, speed_value(self.current_speed())) == X87Ordering::Less {
            self.current_speed_bits = stored_speed(distance);
        }
        if self.target_speed_is_zero()
            && speed_is_zero(self.current_speed_bits)
            && facts.distance > 0
        {
            self.current_speed_bits = MIN_CREEP_SPEED.bits();
        }
    }

    pub(crate) fn slow_for_arrival(&mut self, distance: i32) {
        if distance < ARRIVAL_STOP {
            self.target_speed_bits = NativeF64Bits::POSITIVE_ZERO.bits();
        } else if distance < ARRIVAL_HALF {
            self.target_speed_bits = HALF_SPEED.bits();
        } else if distance < ARRIVAL_THREE_QUARTERS {
            self.target_speed_bits = THREE_QUARTER_SPEED.bits();
        }
    }

    pub(crate) fn request_full_speed(&mut self) {
        self.target_speed_bits = NativeF64Bits::ONE.bits();
    }

    pub(crate) fn request_stop(&mut self) {
        self.target_speed_bits = NativeF64Bits::POSITIVE_ZERO.bits();
    }

    pub(crate) fn halt(&mut self) {
        self.target_speed_bits = NativeF64Bits::POSITIVE_ZERO.bits();
        self.current_speed_bits = NativeF64Bits::POSITIVE_ZERO.bits();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_target_speed_for_test(&mut self, target_speed: SimFixed) {
        self.target_speed_bits = target_speed.to_num::<f64>().to_bits();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_current_speed_for_test(&mut self, current_speed: SimFixed) {
        self.current_speed_bits = current_speed.to_num::<f64>().to_bits();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_target_speed_bits_for_test(&mut self, bits: NativeF64Bits) {
        self.target_speed_bits = bits.bits();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_current_speed_bits_for_test(&mut self, bits: NativeF64Bits) {
        self.current_speed_bits = bits.bits();
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct FlightAttitude {
    pitch: crate::util::fixed_math::SimFixed,
}

impl FlightAttitude {
    pub(crate) fn blocks_landing(&self) -> bool {
        self.pitch > crate::util::fixed_math::SIM_ZERO
    }

    pub(crate) fn is_level(&self) -> bool {
        self.pitch == crate::util::fixed_math::SIM_ZERO
    }

    pub(crate) fn approach(
        &mut self,
        distance: i32,
        slowdown: i32,
        angle: crate::util::fixed_math::SimFixed,
    ) {
        if distance >= slowdown || slowdown <= 0 {
            return;
        }

        let numerator = i128::from(slowdown) - i128::from(distance);
        let bits = i128::from(angle.to_bits()) * numerator * 5 / (i128::from(slowdown) * 2);
        self.pitch = crate::util::fixed_math::SimFixed::from_bits(
            bits.min(i128::from(angle.to_bits()))
                .clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32,
        );
    }

    pub(crate) fn settle(&mut self) {
        if self.blocks_landing() {
            self.pitch = (self.pitch - crate::util::fixed_math::SimFixed::lit("0.02"))
                .max(crate::util::fixed_math::SIM_ZERO);
        }
    }
}

pub(crate) enum TakeoffFacing {
    Unchanged,
    PrimaryToDestination,
    SecondaryToPrimaryDestination,
}

impl FlyRuntime {
    pub(crate) fn link(&mut self, airport_bound: bool) {
        self.airport_bound = airport_bound;
    }

    pub(crate) fn airport_bound(&self) -> bool {
        self.airport_bound
    }

    pub(crate) fn has_phase_callback(&self) -> bool {
        self.taking_off || self.landing
    }

    pub(crate) fn landing(&self) -> bool {
        self.landing
    }

    pub(crate) fn taking_off(&self) -> bool {
        self.taking_off
    }

    pub(crate) fn moving(&self) -> bool {
        self.moving
    }

    pub(crate) fn is_moving_now(&self) -> bool {
        !speed_is_zero(self.current_speed_bits)
    }

    pub(crate) fn landing_effect_latched(&self) -> bool {
        self.landing_effect_latched
    }

    pub(crate) fn advance_fall(&mut self, dead: bool) -> i32 {
        self.fall_counter = self.fall_counter.wrapping_add(if dead { 1 } else { 3 });
        self.fall_counter
    }

    pub(crate) fn fall_counter(&self) -> i32 {
        self.fall_counter
    }

    pub(crate) fn start_spin(&mut self, rate: i32) {
        self.spinning = true;
        self.spin_rate = rate;
    }

    pub(crate) fn clear_fall(&mut self) {
        self.fall_counter = 0;
    }

    pub(crate) fn spin(&self) -> Option<i32> {
        self.spinning.then_some(self.spin_rate)
    }

    pub(crate) fn spin_step(&mut self, powered: bool) -> Option<u16> {
        if !self.spinning {
            return None;
        }
        if powered {
            self.spinning = false;
            return None;
        }
        let turn = self.spin_rate.wrapping_shl(8) as u16;
        let step = self.spin_rate.wrapping_abs().min(1);
        self.spin_rate = if self.spin_rate < 0 {
            self.spin_rate.wrapping_add(step)
        } else {
            self.spin_rate.wrapping_sub(step)
        };
        Some(turn)
    }

    pub(crate) fn admit_landing_effect(&mut self, height: i32) -> bool {
        if self.landing_effect_latched || height >= 300 {
            return false;
        }
        self.landing_effect_latched = true;
        true
    }

    pub(crate) fn finish_landing(&mut self) {
        self.landing = false;
        self.taking_off = false;
    }

    pub(crate) fn finish_destination(&mut self) {
        self.moving = false;
    }

    pub(crate) fn clear_destination(&mut self) {
        self.destination = [0; 3];
    }

    pub(crate) fn null_destination(&mut self, current: DriveCoord, height: i32, base: i32) -> bool {
        let begin = (height > base || self.taking_off) && !self.landing;
        self.destination = if begin {
            [current.x, current.y, current.z]
        } else {
            [0; 3]
        };
        self.cruise_mode = false;
        begin
    }

    pub(crate) fn reject_landing_cell(&mut self) {
        self.taking_off = true;
    }

    pub(crate) fn complete_takeoff(&mut self, height: i32, landing_base: i32) -> TakeoffFacing {
        let height = height.wrapping_sub(landing_base);
        let target = self.target_height.wrapping_sub(landing_base);
        self.taking_off = false;
        self.landing = false;
        if height > target.wrapping_sub(target / 3) {
            TakeoffFacing::SecondaryToPrimaryDestination
        } else if height > target / 2 {
            TakeoffFacing::PrimaryToDestination
        } else {
            TakeoffFacing::Unchanged
        }
    }

    pub(crate) fn destination(&self) -> DriveCoord {
        let [x, y, z] = self.destination;
        DriveCoord { x, y, z }
    }

    pub(crate) fn cruise_mode(&self) -> bool {
        self.cruise_mode
    }

    pub(crate) fn restore_flight_level(&mut self, flight_level: i32) {
        if !self.landing
            && !self.taking_off
            && X::compare(
                speed_value(self.target_speed()),
                speed_value(NativeF64Bits::ONE),
            ) != X87Ordering::Less
            && self.target_height == 0
        {
            self.target_height = flight_level;
        }
    }

    pub(crate) fn set_flight_level(&mut self, flight_level: i32) {
        self.target_height = flight_level;
    }

    pub(crate) fn resume_hunt(&mut self, flight_level: i32) {
        self.landing = false;
        self.target_height = flight_level;
    }

    pub(crate) fn hunt_destination(&mut self, at: DriveCoord) {
        self.destination = [at.x, at.y, at.z];
    }

    pub(crate) fn prepare_process(&mut self, mission: crate::sim::mission::MissionId) {
        if mission
            == crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter)
        {
            self.cruise_mode = false;
        }
    }

    pub(crate) fn select_destination_mode(
        &mut self,
        ground: i32,
        armed: bool,
        aircraft_ready: bool,
        non_landable_aircraft: bool,
    ) {
        self.cruise_mode = self.destination[2] > ground.wrapping_add(120)
            || armed
            || aircraft_ready
            || non_landable_aircraft;
    }

    pub(crate) fn force_non_landable_flight(&mut self, flight_level: i32) {
        self.cruise_mode = true;
        self.landing = false;
        self.taking_off = false;
        self.target_height = flight_level;
    }

    pub(crate) fn ignores_destination(&self, request: DriveCoord) -> bool {
        self.landing
            && (self.destination[0] / 256) as i16 == (request.x / 256) as i16
            && (self.destination[1] / 256) as i16 == (request.y / 256) as i16
    }

    pub(crate) fn retain_destination(
        &mut self,
        request: DriveCoord,
        armed_flight_level: Option<i32>,
        ground: impl FnOnce() -> i32,
    ) {
        self.moving = true;
        self.destination = [request.x, request.y, request.z];
        if let Some(flight_level) = armed_flight_level {
            self.destination[2] = ground().wrapping_add(flight_level);
        }
    }

    pub(crate) fn height_hash_fields(&self) -> (i32, bool, bool) {
        (self.target_height, self.taking_off, self.landing)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn target_height(&self) -> i32 {
        self.target_height
    }

    pub(crate) fn should_begin_takeoff(
        &self,
        health: i32,
        height: impl FnOnce() -> i32,
        landing_base: i32,
    ) -> bool {

        health > 0 && !self.taking_off && (self.landing || height() <= landing_base)
    }

    pub(crate) fn begin_takeoff(&mut self, flight_level: i32) {
        self.landing = false;
        self.taking_off = true;
        self.target_height = flight_level;
    }

    pub(crate) fn begin_landing(&mut self) {
        self.taking_off = false;
        self.landing = true;
        self.landing_effect_latched = false;
        self.target_height = 0;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mission_phase(&self, height: i32) -> AirMovePhase {
        if height == 0 && self.target_height == 0 {
            AirMovePhase::Landed
        } else if height < self.target_height {
            AirMovePhase::Ascending
        } else if height > self.target_height {
            AirMovePhase::Descending
        } else {
            AirMovePhase::Cruising
        }
    }

    pub(crate) fn step_height(&self, input: HeightInput) -> HeightOutput {
        let HeightInput {
            world_z,
            ground_z,
            mut on_bridge,
            bridge_deck_z,
            health,
            has_passenger,
            is_dropship,
            flight_level,
            hunter_seeker,
        } = input;

        let on_bridge_surface_z = bridge_deck_z
            .unwrap_or_else(|| super::ground_pose::z_at_height(ground_z, 0, true));
        let reached_bridge = !on_bridge && bridge_deck_z.is_some_and(|deck| world_z >= deck);
        let surface_z = if on_bridge || reached_bridge {
            on_bridge_surface_z
        } else {
            ground_z
        };
        let mut height = world_z.wrapping_sub(surface_z);
        let mut output_z = world_z;
        if height < self.target_height && health > 0 {
            let ordinary = if has_passenger { 10 } else { 20 };

            let ordinary = hunter_seeker.map_or(ordinary, |climb| {
                if self.taking_off {
                    climb.emerge
                } else {
                    climb.ascent
                }
            });
            let rate = if is_dropship { 16 } else { ordinary };
            let step = self.target_height.wrapping_sub(height).min(rate);

            output_z = surface_z.wrapping_add(height).wrapping_add(step);
            on_bridge = false;
        }

        let descended = height > self.target_height || health == 0;
        if descended {
            let delta = height.wrapping_sub(self.target_height);
            let step = if is_dropship {
                if self.landing {
                    delta.min((delta / 20 + 10).min(48))
                } else {
                    height.min(if self.target_height == flight_level {
                        16
                    } else {
                        6
                    })
                }
            } else {

                let hunter_descent = hunter_seeker.map(|climb| delta.min(climb.descent));
                hunter_descent.unwrap_or_else(|| delta.min(delta / 20).clamp(20, 50))
            };
            height = height.wrapping_sub(step);
            if health == 0 && height <= 1 {
                height = 1;
            } else if height <= 0 {
                height = 0;
                if reached_bridge {
                    on_bridge = true;
                }
            }
            output_z = surface_z.wrapping_add(height);
        }
        HeightOutput {
            world_z: output_z,
            on_bridge,
            height: output_z.wrapping_sub(if on_bridge { on_bridge_surface_z } else { ground_z }),
            descended,
        }
    }
}

pub(crate) struct HeightInput {
    pub world_z: i32,
    pub ground_z: i32,
    pub on_bridge: bool,
    pub bridge_deck_z: Option<i32>,
    pub health: i32,
    pub has_passenger: bool,
    pub is_dropship: bool,
    pub flight_level: i32,

    pub hunter_seeker: Option<crate::rules::ares_techno_type::HunterSeekerClimb>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HeightOutput {
    pub world_z: i32,
    pub on_bridge: bool,
    pub height: i32,

    descended: bool,
}

impl HeightOutput {

    pub(crate) fn descended(&self) -> bool {
        self.descended
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn ares_hunter_seeker_climbs_and_descends_at_its_speeds() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let climb = crate::rules::ares_techno_type::HunterSeekerClimb {
            ascent: 7,
            descent: 9,
            emerge: 3,
        };
        let step = |state: &FlyRuntime, world_z| {
            state
                .step_height(HeightInput {
                    world_z,
                    ground_z: 0,
                    on_bridge: false,
                    bridge_deck_z: None,
                    health: 100,
                    has_passenger: false,
                    is_dropship: false,
                    flight_level: 600,
                    hunter_seeker: Some(climb),
                })
                .height
        };
        let mut state = FlyRuntime::default();
        state.begin_takeoff(600);
        assert_eq!(step(&state, 100), 103);
        state.set_flight_level(600);
        state.taking_off = false;
        assert_eq!(step(&state, 100), 107);
        assert_eq!(step(&state, 596), 600);
        assert_eq!(step(&state, 700), 691);
        assert_eq!(step(&state, 605), 600);
    }
}
