use crate::rules::ini_parser::IniSection;
use crate::util::fixed_math::SimFixed;

#[derive(Debug, Clone, PartialEq)]
pub struct IceRules {

    pub growth_rate: f64,

    pub solidify_frame_time: i32,

    pub cracking_weight: SimFixed,

    pub breaking_weight: SimFixed,

    pub crack_sounds: Vec<String>,
}

const CRACKING_WEIGHT: f64 = 2.0;
const BREAKING_WEIGHT: f64 = 4.0;

impl Default for IceRules {
    fn default() -> Self {
        Self {
            growth_rate: 1.0,
            solidify_frame_time: 500,
            cracking_weight: weight(CRACKING_WEIGHT),
            breaking_weight: weight(BREAKING_WEIGHT),
            crack_sounds: Vec::new(),
        }
    }
}

fn weight(value: f64) -> SimFixed {
    SimFixed::saturating_from_num(value as f32)
}

impl IceRules {

    pub(crate) fn read_audio_visual(&mut self, audio_visual: &IniSection) {
        self.growth_rate = audio_visual.read_double("IceGrowthRate", self.growth_rate);
        self.solidify_frame_time =
            audio_visual.read_int("IceSolidifyFrameTime", self.solidify_frame_time);
    }

    pub(crate) fn read_general(&mut self, general: &IniSection) {
        self.cracking_weight = weight(general.read_double("IceCrackingWeight", CRACKING_WEIGHT));
        self.breaking_weight = weight(general.read_double("IceBreakingWeight", BREAKING_WEIGHT));
    }
}
