use super::options::RmgOptions;
use super::settings::RmgSettings;

pub trait RandomRanged {

    fn ranged(&mut self, min: i32, max: i32) -> i32;

    fn next_u32(&mut self) -> u32;
}

const MAP_TYPES: usize = 5;

const WATER_MIN: [i32; MAP_TYPES] = [75, 0, 50, 0, 0];
const WATER_MAX: [i32; MAP_TYPES] = [100, 25, 100, 100, 100];
const RUGGEDNESS_MIN: [i32; MAP_TYPES] = [20, 20, 20, 20, 20];
const RUGGEDNESS_MAX: [i32; MAP_TYPES] = [100, 100, 100, 100, 100];
const URBAN_MIN: [i32; MAP_TYPES] = [0, 0, 0, 0, 0];
const URBAN_MAX: [i32; MAP_TYPES] = [50, 100, 100, 100, 0];
const ACCESSIBILITY_MIN: [i32; MAP_TYPES] = [0, 0, 0, 0, 0];
const ACCESSIBILITY_MAX: [i32; MAP_TYPES] = [100, 100, 100, 100, 20];
const REGION_SIZE_MIN: [i32; MAP_TYPES] = [50, 0, 35, 0, 0];
const REGION_SIZE_MAX: [i32; MAP_TYPES] = [100, 100, 100, 100, 50];

const TIBERIUM_PER_RESOURCE_STEP: i32 = 0x14;

pub fn derive_from_map_type(
    options: &mut RmgOptions,
    settings: &RmgSettings,
    rng: &mut impl RandomRanged,
) {
    let bucket = options.map_type.clamp(0, MAP_TYPES as i32 - 1) as usize;

    options.water_amount = rng.ranged(WATER_MIN[bucket], WATER_MAX[bucket]);
    options.ruggedness = rng.ranged(RUGGEDNESS_MIN[bucket], RUGGEDNESS_MAX[bucket]);
    options.urban_presence = rng.ranged(URBAN_MIN[bucket], URBAN_MAX[bucket]);
    options.accessibility = rng.ranged(ACCESSIBILITY_MIN[bucket], ACCESSIBILITY_MAX[bucket]);
    options.region_size = rng.ranged(REGION_SIZE_MIN[bucket], REGION_SIZE_MAX[bucket]);

    options.tiberium = options.resources * TIBERIUM_PER_RESOURCE_STEP;
    options.tiberium_layout = rng.ranged(0, 100);

    let mut min = settings.vegetation_min[bucket].clamp(0, 100);
    let max = settings.vegetation_max[bucket].clamp(0, 100);
    if max < min {
        min = max;
    }
    options.vegetation = rng.ranged(min, max);

    options.seed = rng.ranged(0, 0xFFFF);
}

const THEATER_THRESHOLD: i32 = 0x31;

pub fn randomize(
    options: &mut RmgOptions,
    settings: &RmgSettings,
    rng: &mut impl RandomRanged,
    description: &str,
) {
    options.theater = i32::from(rng.ranged(0, 100) > THEATER_THRESHOLD);
    options.map_type = rng.ranged(1, 4);
    options.time = rng.ranged(0, 3);
    randomize_rest(options, settings, rng, description);
}

pub fn randomize_from_combos(
    options: &mut RmgOptions,
    settings: &RmgSettings,
    rng: &mut impl RandomRanged,
    description: &str,
    map_types: &[i32],
    theaters: &[i32],
) {
    options.map_type = map_types[rng.ranged(0, map_types.len() as i32 - 1) as usize];
    options.theater = theaters[rng.ranged(0, theaters.len() as i32 - 1) as usize];
    options.urban_areas = rng.next_u32() & 1 != 0;
    options.time = rng.ranged(0, 3);
    randomize_rest(options, settings, rng, description);
}

fn randomize_rest(
    options: &mut RmgOptions,
    settings: &RmgSettings,
    rng: &mut impl RandomRanged,
    description: &str,
) {
    options.resources = rng.ranged(0, 3);

    let size = rng.ranged(0, 3);
    options.width = size;
    options.height = size;

    derive_from_map_type(options, settings, rng);

    options.description = description.into();
    options.seed = rng.ranged(0, 0xFFFF);

    options.normalize();
}
