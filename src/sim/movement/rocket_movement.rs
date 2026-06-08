use crate::rules::missile_spawn::{MissileSpawnParams, RocketTypeExt};
use crate::sim::components::DriveCoord;
use crate::sim::timer::CdTimer;
use crate::util::direction_tables::{facing16_between, native_atan_from_table};
use crate::util::lepton::lepton_to_cell_packed;
use crate::util::native_trig::facing_step_world_xy;
use crate::util::native_x87::{
    MaskedX87Chop53 as M, MaskedX87Ordering, MaskedX87Value, NativeF32Bits, NativeF64Bits,
    X87Chop53, X87Ordering, sqrt_approx_f32, sqrt_approx_length,
};
use crate::util::retail_trig::TrigTable;

const STATE_IDLE: i32 = 0;
const STATE_PAUSE: i32 = 1;
const STATE_TILT: i32 = 2;
const STATE_CLIMB: i32 = 3;
const STATE_CRUISE: i32 = 4;
const STATE_DIVE: i32 = 5;
const STATE_RAISE: i32 = 6;

pub(crate) const PUFF_DRAW_FLAGS: u32 = 0x600;

const HALF_PI: NativeF64Bits = NativeF64Bits::from_bits(0x3FF9_21FB_5444_2D18);

const NEG_HALF_PI: NativeF64Bits = NativeF64Bits::from_bits(0xBFF9_21FB_5444_2D18);

const UNTRACKED_CELL: (i16, i16) = (0, 0);

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RocketRuntime {

    destination: DriveCoord,

    mission_timer: CdTimer,

    mission_timer_rate: i32,

    #[serde(deserialize_with = "deserialize_trailer_timer_after_load")]
    trailer_timer: CdTimer,

    mission_state: i32,

    current_speed: u64,

    resubmit_latch: bool,

    spawner_is_elite: bool,

    current_pitch: u32,

    cruise_start_distance: i32,
}

fn deserialize_trailer_timer_after_load<'de, D>(deserializer: D) -> Result<CdTimer, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let saved = <CdTimer as serde::Deserialize>::deserialize(deserializer)?;
    Ok(CdTimer::from_raw(saved.start_frame(), 0))
}

impl RocketRuntime {

    pub(crate) fn constructed(binary_frame: u32) -> Self {
        let now = binary_frame as i32;
        Self {
            destination: DriveCoord { x: 0, y: 0, z: 0 },
            mission_timer: CdTimer::started(now, 0),
            mission_timer_rate: 0,
            trailer_timer: CdTimer::started(now, 0),
            mission_state: STATE_IDLE,
            current_speed: NativeF64Bits::POSITIVE_ZERO.bits(),
            resubmit_latch: true,
            spawner_is_elite: false,
            current_pitch: NativeF32Bits::POSITIVE_ZERO.bits(),
            cruise_start_distance: 0,
        }
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.destination != (DriveCoord { x: 0, y: 0, z: 0 })
    }

    pub(crate) fn is_moving_now(&self) -> bool {
        (STATE_CLIMB..=STATE_DIVE).contains(&self.mission_state)
    }

    fn mission_timer_done(&self, frame: i32) -> bool {
        self.mission_timer_rate == 0 || self.mission_timer.remaining(frame) == 0
    }

    fn start_mission_timer(&mut self, frame: i32, frames: i32) {
        self.mission_timer = CdTimer::started(frame, frames);
        self.mission_timer_rate = frames;
    }

    fn pitch_value(&self) -> MaskedX87Value {
        f32_value(NativeF32Bits::from_bits(self.current_pitch))
    }

    pub fn draw_pitch(&self) -> f32 {
        f32::from_bits(self.current_pitch)
    }

    pub fn draw_key_bits(&self, block: &MissileSpawnParams) -> Option<u32> {
        let pitch = self.pitch_value();
        let half_pi = f64_value(HALF_PI);

        let equal = |value| {
            matches!(
                M::compare(pitch, value),
                MaskedX87Ordering::Equal | MaskedX87Ordering::Unordered
            )
        };
        if equal(M::load_i32(0)) {
            Some(0)
        } else if equal(M::mul(f32_value(block.pitch_initial), half_pi)) {
            Some(0x20)
        } else if equal(f32_value(NativeF32Bits::from_bits(quarter_turns(
            block.pitch_final,
        )))) {
            Some(0x40)
        } else {
            None
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_mission_state_for_test(&mut self, state: i32) {
        self.mission_state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mission_state_for_test(&self) -> i32 {
        self.mission_state
    }

    pub(crate) fn destination(&self) -> DriveCoord {
        self.destination
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn current_speed_for_test(&self) -> f64 {
        f64::from_bits(self.current_speed)
    }
}

pub(crate) trait RocketHost {

    fn binary_frame(&self) -> u32;
    fn trig(&self) -> &TrigTable;

    fn jim_only_map(&self) -> bool;

    fn spawn_owner_is_elite(&self) -> bool;

    fn location(&self) -> [i32; 3];

    fn set_location(&mut self, coord: [i32; 3]);

    fn height(&self) -> i32;

    fn type_speed(&self) -> i32;

    fn in_bounds(&self, cell: (i16, i16)) -> bool;

    fn mark(&mut self, put: bool);

    fn submit_display(&mut self);

    fn tracker_cell(&self) -> (i16, i16);

    fn tracker_add(&mut self);

    fn tracker_update(&mut self, cell: (i16, i16));

    fn tracker_remove(&mut self);

    fn is_alive(&self) -> bool;

    fn health(&self) -> i32;

    fn facing(&self) -> u16;

    fn set_facing(&mut self, facing: u16);

    fn anim(&mut self, name: &str, coord: [i32; 3], delay: i32, z_adjust: i32);

    fn aux_sound(&mut self, coord: [i32; 3]);

    fn structural_bridge_floor_and_deck(&self) -> Option<(i32, i32)>;

    fn explosion(&mut self, damage: i32, warhead: &str, coord: [i32; 3]);

    fn combat_light(&mut self, damage: i32, warhead: &str, coord: [i32; 3]);

    fn area_damage(&mut self, coord: [i32; 3], damage: i32, warhead: &str);

    fn weapon_detonation(&mut self, weapon: &str, coord: [i32; 3]);

    fn uninit(&mut self);
}

pub fn move_to(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    to: DriveCoord,
    binary_frame: u32,
) {
    if rocket.is_moving() {
        return;
    }
    let frames = if block.pause_frames != 0 {
        rocket.mission_state = STATE_PAUSE;
        block.pause_frames
    } else {
        rocket.mission_state = STATE_TILT;
        block.tilt_frames
    };
    rocket.start_mission_timer(binary_frame as i32, frames);
    rocket.current_pitch = quarter_turns(block.pitch_initial);
    rocket.destination = to;
}

pub(crate) fn process(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    cmisl: bool,
    ext: &RocketTypeExt<'_>,
    host: &mut impl RocketHost,
) {
    let frame = host.binary_frame() as i32;
    match rocket.mission_state {
        STATE_PAUSE => pause(rocket, block, cmisl, ext, frame, host),
        STATE_TILT => tilt(rocket, block, ext, frame, host),
        STATE_CLIMB => climb(rocket, block, host),
        STATE_CRUISE => {
            if !cruise(rocket, block, ext, host) {
                return;
            }
        }
        STATE_DIVE => {
            if predicted_impact(rocket, block, ext, host) {
                return;
            }
            dive(rocket, block, host);
        }
        STATE_RAISE => raise(rocket, block, ext, frame, host),
        _ => {}
    }
    tail(rocket, block, ext, frame, host);
}

fn pause(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    cmisl: bool,
    ext: &RocketTypeExt<'_>,
    frame: i32,
    host: &mut impl RocketHost,
) {
    rocket.current_speed = NativeF64Bits::POSITIVE_ZERO.bits();
    rocket.spawner_is_elite = host.spawn_owner_is_elite();
    if cmisl {
        if rocket.trailer_timer.remaining(frame) == 0 {

            takeoff_puff(ext, host);
            rocket.trailer_timer = CdTimer::started(frame, 0x18);
        }
        if rocket.resubmit_latch {
            host.mark(false);
            rocket.resubmit_latch = false;
            host.submit_display();
            host.mark(true);
        }
    } else {
        rocket.resubmit_latch = true;
    }
    if rocket.mission_timer_done(frame) {
        rocket.mission_state = if cmisl { STATE_RAISE } else { STATE_TILT };
        rocket.start_mission_timer(frame, block.tilt_frames);
    }
}

fn tilt(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    ext: &RocketTypeExt<'_>,
    frame: i32,
    host: &mut impl RocketHost,
) {
    rocket.current_speed = NativeF64Bits::POSITIVE_ZERO.bits();
    rocket.spawner_is_elite = host.spawn_owner_is_elite();
    if rocket.mission_timer_done(frame) {
        rocket.current_pitch = quarter_turns(block.pitch_final);
        rocket.mission_state = STATE_CLIMB;
        if host.tracker_cell() == UNTRACKED_CELL {
            host.tracker_add();
        }

        takeoff_puff(ext, host);
        host.aux_sound(host.location());
        return;
    }
    let half_pi = f64_value(HALF_PI);
    let initial = M::mul(f32_value(block.pitch_initial), half_pi);
    let last = M::mul(f32_value(block.pitch_final), half_pi);
    let rate = rocket.mission_timer_rate;
    let progress = M::div(
        M::load_i32(rate.wrapping_sub(rocket.mission_timer.remaining(frame))),
        M::load_i32(rate),
    );
    rocket.current_pitch = store_f32(M::add(M::mul(M::sub(last, initial), progress), initial));
}

fn climb(rocket: &mut RocketRuntime, block: &MissileSpawnParams, host: &mut impl RocketHost) {
    if !rocket.resubmit_latch {
        host.mark(false);
        rocket.resubmit_latch = true;
        host.submit_display();
        host.mark(true);
    }
    accelerate(rocket, block, &*host);
    if host.height() < block.altitude {
        return;
    }
    rocket.mission_state = STATE_CRUISE;
    let here = host.location();
    rocket.cruise_start_distance = sqrt_approx_length([
        here[1].wrapping_sub(rocket.destination.y),
        here[0].wrapping_sub(rocket.destination.x),
    ]);
}

fn cruise(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    ext: &RocketTypeExt<'_>,
    host: &mut impl RocketHost,
) -> bool {
    if host.height() <= 0 {
        detonate(rocket, block, ext, host);
        return false;
    }
    accelerate(rocket, block, &*host);
    let destination = rocket.destination;
    if !block.lazy_curve || rocket.cruise_start_distance == 0 {

        let zero = M::load_i32(0);
        let pitch = rocket.pitch_value();
        if M::compare(pitch, zero) == MaskedX87Ordering::Greater {
            let lowered = M::sub(pitch, f32_value(block.turn_rate));
            rocket.current_pitch = store_f32(lowered);

            if matches!(
                M::compare(lowered, zero),
                MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
            ) {
                rocket.current_pitch = NativeF32Bits::POSITIVE_ZERO.bits();
            }
        }
        let here = host.location();
        let above = here[2].wrapping_sub(destination.z);
        let coords = host.location();
        let distance = sqrt_approx_length([
            coords[2].wrapping_sub(here[2]),
            coords[1].wrapping_sub(destination.y),
            coords[0].wrapping_sub(destination.x),
        ]);
        if distance <= above {
            rocket.mission_state = STATE_DIVE;
        }
    } else {

        if predicted_impact(rocket, block, ext, host) {
            return false;
        }
        let coords = host.location();
        let left = sqrt_approx_length([
            coords[1].wrapping_sub(destination.y),
            coords[0].wrapping_sub(destination.x),
        ]);
        let share = M::div(M::load_i32(left), M::load_i32(rocket.cruise_start_distance));
        let angle = target_angle(destination, host.location(), host.jim_only_map());
        let rest = M::sub(f64_value(NativeF64Bits::ONE), share);
        let toward_final = M::mul(
            M::mul(f32_value(block.pitch_final), share),
            f64_value(HALF_PI),
        );
        rocket.current_pitch = store_f32(M::add(toward_final, M::mul(angle, rest)));
    }

    let coords = host.location();
    let facing = facing16_between([coords[0], coords[1]], [destination.x, destination.y]);
    host.set_facing(facing);
    true
}

fn dive(rocket: &mut RocketRuntime, block: &MissileSpawnParams, host: &mut impl RocketHost) {
    let angle = target_angle(rocket.destination, host.location(), host.jim_only_map());
    let zero = M::load_i32(0);
    let pitch = rocket.pitch_value();
    let turn = f32_value(block.turn_rate);
    let difference = M::sub(angle, pitch);

    let negative = matches!(
        M::compare(difference, zero),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    );
    let magnitude = if negative {
        M::neg(difference)
    } else {
        difference
    };
    rocket.current_pitch = store_f32(
        if M::compare(magnitude, turn) != MaskedX87Ordering::Greater {
            M::add(pitch, difference)
        } else if negative {
            M::sub(pitch, turn)
        } else {
            M::add(turn, pitch)
        },
    );
}

fn raise(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    ext: &RocketTypeExt<'_>,
    frame: i32,
    host: &mut impl RocketHost,
) {
    rocket.spawner_is_elite = host.spawn_owner_is_elite();
    if rocket.trailer_timer.remaining(frame) == 0 {

        takeoff_puff(ext, host);
        rocket.trailer_timer = CdTimer::started(frame, 0x18);
    }
    let here = host.location();
    if !rocket.mission_timer_done(frame) {
        let raised = [here[0], here[1], here[2].wrapping_add(block.raise_rate)];
        if host.in_bounds(cell_of(raised)) {
            host.set_location(raised);
        }
        return;
    }
    rocket.current_pitch = quarter_turns(block.pitch_final);
    if host.tracker_cell() == UNTRACKED_CELL {
        host.aux_sound(host.location());
        host.tracker_add();
    }
    rocket.trailer_timer = CdTimer::started(frame, 0);
    rocket.mission_state = STATE_CLIMB;
}

fn tail(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    ext: &RocketTypeExt<'_>,
    frame: i32,
    host: &mut impl RocketHost,
) {

    if rocket.is_moving_now() && rocket.trailer_timer.remaining(frame) == 0 {
        if let Some(anim) = ext.trailer_anim {
            host.anim(anim, host.location(), 0, 0);
        }
        rocket.trailer_timer = CdTimer::started(frame, ext.trailer_separation);
    }
    let speed = f64_value(NativeF64Bits::from_bits(rocket.current_speed));
    if M::compare(speed, M::load_i32(0)) != MaskedX87Ordering::Greater {
        return;
    }
    let speed = M::load_i32(M::ftol_i32_low_masked(speed));
    let next = along_nose(rocket, &*host, speed);
    if host.in_bounds(cell_of(next)) {
        host.set_location(next);
    }
    let cell = cell_of(host.location());
    if cell != host.tracker_cell() && host.is_alive() {
        host.tracker_update(cell);
    }
    if host.health() <= 0 {
        detonate(rocket, block, ext, host);
    }
}

fn takeoff_puff(ext: &RocketTypeExt<'_>, host: &mut impl RocketHost) {
    if let Some(anim) = ext.takeoff_anim {
        host.anim(anim, host.location(), 2, -10);
    }
}

fn accelerate(rocket: &mut RocketRuntime, block: &MissileSpawnParams, host: &impl RocketHost) {
    let speed = M::add(
        f32_value(block.acceleration),
        f64_value(NativeF64Bits::from_bits(rocket.current_speed)),
    );
    rocket.current_speed = store_f64(speed);
    let limit = M::load_i32(host.type_speed());

    if matches!(
        M::compare(
            limit,
            f64_value(NativeF64Bits::from_bits(rocket.current_speed))
        ),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    ) {
        rocket.current_speed = store_f64(limit);
    }
}

fn predicted_impact(
    rocket: &mut RocketRuntime,
    block: &MissileSpawnParams,
    ext: &RocketTypeExt<'_>,
    host: &mut impl RocketHost,
) -> bool {
    let here = host.location();
    let nose = M::ftol_i32_low_masked(M::add(
        M::mul(
            host.trig().sin_from_table(rocket.pitch_value()).into(),
            M::load_i32(block.body_length),
        ),
        M::load_i32(here[2]),
    ));
    let floor = rocket.destination.z;
    let impact = nose <= floor
        || host
            .structural_bridge_floor_and_deck()
            .is_some_and(|(cell_floor, deck)| cell_floor == floor && nose <= deck)
        || host.height() <= 0;
    if impact {
        detonate(rocket, block, ext, host);
    }
    impact
}

fn detonate(
    rocket: &RocketRuntime,
    block: &MissileSpawnParams,
    ext: &RocketTypeExt<'_>,
    host: &mut impl RocketHost,
) {
    host.tracker_remove();
    let impact = along_nose(rocket, &*host, M::load_i32(block.body_length));
    let elite = rocket.spawner_is_elite;
    if let Some(weapon) = ext.weapon(elite) {
        host.weapon_detonation(weapon, impact);
        host.uninit();
        return;
    }
    let damage = block.damage_for(elite);
    let warhead = block.warhead_for(elite);
    host.explosion(damage, warhead, impact);
    host.combat_light(damage, warhead, impact);
    host.area_damage(impact, damage, warhead);
    host.uninit();
}

fn along_nose(rocket: &RocketRuntime, host: &impl RocketHost, length: MaskedX87Value) -> [i32; 3] {
    let here = host.location();
    let pitch = rocket.pitch_value();
    let horizontal =
        M::ftol_i32_low_masked(M::mul(host.trig().cos_from_table(pitch).into(), length));
    let [x, y] = facing_step_world_xy([here[0], here[1]], host.facing(), horizontal);
    let z = M::ftol_i32_low_masked(M::add(
        M::mul(host.trig().sin_from_table(pitch).into(), length),
        M::load_i32(here[2]),
    ));
    [x, y, z]
}

fn target_angle(destination: DriveCoord, here: [i32; 3], jim_only_map: bool) -> MaskedX87Value {
    let dz = destination.z.wrapping_sub(here[2]);
    let squared = crate::util::native_coord::squared_xy_leptons_for_map(
        [destination.x, destination.y],
        [here[0], here[1]],
        jim_only_map,
    );
    let squared = if jim_only_map {
        X87Chop53::load_f64(NativeF64Bits::from_bits((squared as f64).to_bits()))
            .expect("a JIM-only squared distance is finite")
    } else {
        X87Chop53::load_i32(squared as i32)
    };
    let distance =
        X87Chop53::load_f32(sqrt_approx_f32(squared).expect("a finite int32 has a finite root"))
            .expect("Sqrt_Approx returns a finite value");
    if X87Chop53::compare(distance, X87Chop53::load_i32(0)) != X87Ordering::Greater {
        return f64_value(NEG_HALF_PI);
    }
    native_atan_from_table(
        X87Chop53::div(X87Chop53::load_i32(dz), distance).expect("the distance is positive"),
    )
    .into()
}

fn quarter_turns(value: NativeF32Bits) -> u32 {
    store_f32(M::mul(f32_value(value), f64_value(HALF_PI)))
}

fn cell_of(coord: [i32; 3]) -> (i16, i16) {
    (
        lepton_to_cell_packed(coord[0]),
        lepton_to_cell_packed(coord[1]),
    )
}

fn f32_value(bits: NativeF32Bits) -> MaskedX87Value {
    M::load_f32(bits)
}

fn f64_value(bits: NativeF64Bits) -> MaskedX87Value {
    M::load_f64(bits)
}

fn store_f32(value: MaskedX87Value) -> u32 {
    M::store_f32_masked_chop(value).bits()
}

fn store_f64(value: MaskedX87Value) -> u64 {
    M::store_f64_masked_chop(value).bits()
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::rules::missile_spawn::MissileSpawnRules;
    use crate::sim::movement::facing_class::FacingClass;
    use serde_json::{Value, json};

    struct FixtureHost<'a> {
        input: &'a Value,
        frame: u32,
        trig: &'a TrigTable,
        location: [i32; 3],
        facing: FacingClass,
        health: i32,
        tracker_cell: (i16, i16),
        events: Vec<Value>,
        uninit: bool,
    }

    fn int(value: &Value) -> i64 {
        value.as_i64().expect("integer field")
    }

    fn coord(value: &Value) -> [i32; 3] {
        [0, 1, 2].map(|axis| int(&value[axis]) as i32)
    }

    impl RocketHost for FixtureHost<'_> {
        fn binary_frame(&self) -> u32 {
            self.frame
        }
        fn trig(&self) -> &TrigTable {
            self.trig
        }
        fn jim_only_map(&self) -> bool {

            false
        }
        fn spawn_owner_is_elite(&self) -> bool {

            self.input["spawner_veterancy"]
                .as_f64()
                .is_some_and(|veterancy| veterancy as f32 >= 2.0)
        }
        fn location(&self) -> [i32; 3] {
            self.location
        }
        fn set_location(&mut self, coord: [i32; 3]) {
            self.location = coord;
            self.events.push(json!(["set_location", coord]));
        }
        fn height(&self) -> i32 {
            let hill = &self.input["hill"];
            let floor = if !hill.is_null() && i64::from(self.location[0]) >= int(&hill["from_x"]) {
                int(&hill["floor"])
            } else {
                int(&self.input["floor"])
            };
            self.location[2] - floor as i32
        }
        fn type_speed(&self) -> i32 {
            int(&self.input["type_speed"]) as i32
        }
        fn in_bounds(&self, cell: (i16, i16)) -> bool {
            let size = &self.input["map_size"];
            crate::map::playfield::size_diamond_contains(
                int(&size[0]) as i32,
                int(&size[1]) as i32,
                cell,
            )
        }
        fn mark(&mut self, put: bool) {
            self.events.push(json!(["mark", u8::from(put)]));
        }
        fn submit_display(&mut self) {
            self.events.push(json!(["submit"]));
        }
        fn tracker_cell(&self) -> (i16, i16) {
            self.tracker_cell
        }
        fn tracker_add(&mut self) {
            self.tracker_cell = cell_of(self.location);
            let (x, y) = self.tracker_cell;
            self.events.push(json!(["tracker_add", [x, y]]));
        }
        fn tracker_update(&mut self, cell: (i16, i16)) {
            self.tracker_cell = cell;
            self.events
                .push(json!(["tracker_update", [cell.0, cell.1]]));
        }
        fn tracker_remove(&mut self) {
            self.events.push(json!(["tracker_remove"]));
        }
        fn is_alive(&self) -> bool {
            self.input["alive"].as_bool().expect("alive flag")
        }
        fn health(&self) -> i32 {
            self.health
        }
        fn facing(&self) -> u16 {
            self.facing.current(self.frame)
        }
        fn set_facing(&mut self, facing: u16) {
            self.facing.set(facing, self.frame);
        }
        fn anim(&mut self, name: &str, coord: [i32; 3], delay: i32, z_adjust: i32) {
            self.events
                .push(json!(["anim", name, coord, delay, 1, 0x600, z_adjust, 0]));
        }
        fn aux_sound(&mut self, coord: [i32; 3]) {
            self.events
                .push(json!(["aux_sound", self.input["aux_sound"], coord]));
        }
        fn structural_bridge_floor_and_deck(&self) -> Option<(i32, i32)> {
            let (x, y) = cell_of(self.location);
            self.input["bridge_cells"]
                .as_array()
                .expect("bridge cells")
                .contains(&json!([x, y]))
                .then(|| {
                    let floor = int(&self.input["bridge_floor"]) as i32;
                    (
                        floor,
                        floor.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS),
                    )
                })
        }
        fn explosion(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
            let (x, y) = cell_of(coord);
            let land = &self.input["impact_land"];
            self.events.push(json!(["impact_cell", [x, y]]));
            self.events
                .push(json!(["select_anim", damage, warhead, land, coord]));
            self.events.push(json!([
                "anim",
                "explosion",
                coord,
                0,
                1,
                crate::sim::anim_class::COMBAT_EXPLOSION_DRAW_FLAGS,
                crate::sim::anim_class::COMBAT_EXPLOSION_Z_ADJUST,
                0
            ]));
        }
        fn combat_light(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
            self.events
                .push(json!(["combat_light", damage, warhead, coord, 0, 0]));
        }
        fn area_damage(&mut self, coord: [i32; 3], damage: i32, warhead: &str) {
            self.events
                .push(json!(["area_damage", coord, damage, warhead, 1, 0]));
        }
        fn weapon_detonation(&mut self, weapon: &str, coord: [i32; 3]) {
            self.events.push(json!(["weapon", weapon, coord]));
        }
        fn uninit(&mut self) {
            self.uninit = true;
            self.events.push(json!(["uninit"]));
        }
    }

    fn rules(input: &Value) -> MissileSpawnRules {
        let mut rules = MissileSpawnRules::default();
        for (key, block, other, warheads) in [
            ("V3", &mut rules.v3, "V3OTHER", ["V3WH", "V3EWH"]),
            (
                "DMisl",
                &mut rules.dmisl,
                "DMISLOTHER",
                ["DMISLWH", "DMISLEWH"],
            ),
            (
                "CMisl",
                &mut rules.cmisl,
                "CMISLOTHER",
                ["CMISLWH", "CMISLEWH"],
            ),
        ] {
            let row = &input["blocks"][key];
            let bits = |field: &str| NativeF32Bits::from_bits(int(&row[field]) as u32);
            block.type_name = match row["type"].as_str().expect("block type") {
                "owner" => "OWNER".to_string(),
                "other" => other.to_string(),
                _ => String::new(),
            };
            block.pause_frames = int(&row["pause_frames"]) as i32;
            block.tilt_frames = int(&row["tilt_frames"]) as i32;
            block.pitch_initial = bits("pitch_initial");
            block.pitch_final = bits("pitch_final");
            block.turn_rate = bits("turn_rate");
            block.raise_rate = int(&row["raise_rate"]) as i32;
            block.acceleration = bits("acceleration");
            block.altitude = int(&row["altitude"]) as i32;
            block.damage = int(&row["damage"]) as i32;
            block.elite_damage = int(&row["elite_damage"]) as i32;
            block.body_length = int(&row["body_length"]) as i32;
            block.lazy_curve = row["lazy_curve"].as_bool().expect("lazy flag");
            block.warhead = warheads[0].to_string();
            block.elite_warhead = warheads[1].to_string();
        }
        rules
    }

    fn observed(rocket: &RocketRuntime, host: &FixtureHost<'_>) -> Value {
        let d = rocket.destination;
        json!({
            "location": host.location,
            "facing": host.facing.current(host.frame),
            "destination": [d.x, d.y, d.z],
            "mission_timer": [
                rocket.mission_timer.start_frame(),
                rocket.mission_timer.duration(),
                rocket.mission_timer_rate
            ],
            "trailer_timer": [
                rocket.trailer_timer.start_frame(),
                rocket.trailer_timer.duration()
            ],
            "mission_state": rocket.mission_state,
            "current_speed": rocket.current_speed,
            "resubmit_latch": u8::from(rocket.resubmit_latch),
            "spawner_is_elite": u8::from(rocket.spawner_is_elite),
            "current_pitch": rocket.current_pitch,
            "cruise_start_distance": rocket.cruise_start_distance,
            "tracker_cell": [host.tracker_cell.0, host.tracker_cell.1],
        })
    }

    #[test]
    fn draw_key_caches_a_pitched_rocket_only_at_the_stored_pitch_final() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let spawn = &battle.rules.missile_spawn;
        let (block, _) = spawn.rocket_block(&spawn.v3.type_name);
        let mut rocket = RocketRuntime::constructed(0);
        assert_eq!(rocket.draw_key_bits(block), Some(0));
        move_to(&mut rocket, block, DriveCoord { x: 1, y: 1, z: 0 }, 0);
        assert_ne!(rocket.current_pitch, 0);
        assert_eq!(rocket.draw_key_bits(block), None);
        rocket.current_pitch = quarter_turns(block.pitch_final);
        assert_eq!(rocket.draw_key_bits(block), Some(0x40));
        rocket.current_pitch += 1;
        assert_eq!(rocket.draw_key_bits(block), None);
    }

    #[test]
    fn infinite_pitch_initial_starts_and_keys_an_infinite_pitch() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str("[General]\nV3RocketPitchInitial=1e999\n"),
        )
        .unwrap();
        let block = &rules.missile_spawn.v3;
        assert_eq!(block.pitch_initial.bits(), f32::INFINITY.to_bits());
        let mut rocket = RocketRuntime::constructed(0);
        move_to(&mut rocket, block, DriveCoord { x: 1, y: 1, z: 0 }, 0);
        assert_eq!(rocket.current_pitch, f32::INFINITY.to_bits());
        assert_eq!(rocket.draw_key_bits(block), Some(0x20));
    }

    #[test]
    fn jim_only_target_angle_uses_the_true_square() {
        let destination = DriveCoord {
            x: 46_341,
            y: 46_341,
            z: 1_000,
        };
        let here = [0, 0, 0];
        let native = f64::from_bits(super::store_f64(super::target_angle(
            destination,
            here,
            false,
        )));
        let jim_only = f64::from_bits(super::store_f64(super::target_angle(
            destination,
            here,
            true,
        )));
        assert!(native > 1.0, "native steep angle {native}");
        assert!(jim_only < 0.1, "true shallow angle {jim_only}");
    }
}
