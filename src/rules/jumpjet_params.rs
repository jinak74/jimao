use crate::rules::ini_parser::IniSection;
use crate::util::fixed_math::SimFixed;

const CTOR_TURN_RATE: i32 = 4;

const CTOR_SPEED: i32 = 14;

const CTOR_CLIMB: f32 = 5.0;

const CTOR_CRASH: f32 = 5.0;

const CTOR_HEIGHT: i32 = 500;

const CTOR_ACCEL: f32 = 2.0;

const CTOR_WOBBLES: f32 = 0.15;

const CTOR_DEVIATION: i32 = 40;

#[derive(Debug, Clone)]
pub struct JumpjetParams {

    pub turn_rate: i32,

    pub speed: SimFixed,

    pub climb: f32,

    pub crash: f32,

    pub height: i32,

    pub accel: f32,

    pub wobbles: f32,

    pub deviation: i32,

    pub no_wobbles: bool,
}

impl Default for JumpjetParams {

    fn default() -> Self {
        Self {
            turn_rate: CTOR_TURN_RATE,
            speed: SimFixed::from_num(CTOR_SPEED),
            climb: CTOR_CLIMB,
            crash: CTOR_CRASH,
            height: CTOR_HEIGHT,
            accel: CTOR_ACCEL,
            wobbles: CTOR_WOBBLES,
            deviation: CTOR_DEVIATION,
            no_wobbles: false,
        }
    }
}

impl JumpjetParams {

    pub fn from_ini_section(section: &IniSection) -> Self {
        let ctor = Self::default();
        Self {

            turn_rate: section.read_int("JumpjetTurnRate", ctor.turn_rate),

            speed: SimFixed::saturating_from_num(section.read_int("JumpjetSpeed", CTOR_SPEED)),

            climb: section.read_float("JumpjetClimb", ctor.climb),

            crash: section.read_float("JumpjetCrash", ctor.crash),

            height: section.read_int("JumpjetHeight", ctor.height),

            accel: section.read_float("JumpjetAccel", ctor.accel),

            wobbles: section.read_float("JumpjetWobbles", ctor.wobbles),

            deviation: section.read_int("JumpjetDeviation", ctor.deviation),

            no_wobbles: section.read_bool("JumpjetNoWobbles", ctor.no_wobbles),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct JumpjetOverride {
    pub turn_rate: Option<i32>,
    pub speed: Option<i32>,
    pub climb: Option<f32>,
    pub crash: Option<f32>,
    pub height: Option<i32>,
    pub accel: Option<f32>,
    pub wobbles: Option<f32>,
    pub no_wobbles: Option<bool>,
    pub deviation: Option<i32>,
}

impl JumpjetOverride {

    #[cfg(feature = "phobos")]
    pub fn from_section(section: &IniSection) -> Self {
        let read_f32 = |key: &str, current: Option<f32>| {
            section
                .read_phobos_nullable_double(key, current.map(f64::from))
                .map(|value| value as f32)
        };
        Self {
            turn_rate: section.read_phobos_nullable_int("JumpjetTurnRate", None),
            speed: section.read_phobos_nullable_int("JumpjetSpeed", None),
            climb: read_f32("JumpjetClimb", None),
            crash: read_f32("JumpjetCrash", None),
            height: section.read_phobos_nullable_int("JumpjetHeight", None),
            accel: read_f32("JumpjetAccel", None),
            wobbles: read_f32("JumpjetWobbles", None),
            no_wobbles: section.read_phobos_nullable_bool("JumpjetNoWobbles", None),
            deviation: section.read_phobos_nullable_int("JumpjetDeviation", None),
        }
    }

    pub fn apply_to(&self, params: &mut JumpjetParams) {
        if let Some(value) = self.turn_rate {
            params.turn_rate = value;
        }
        if let Some(value) = self.speed {
            params.speed = SimFixed::saturating_from_num(value);
        }
        if let Some(value) = self.climb {
            params.climb = value;
        }
        if let Some(value) = self.crash {
            params.crash = value;
        }
        if let Some(value) = self.height {
            params.height = value;
        }
        if let Some(value) = self.accel {
            params.accel = value;
        }
        if let Some(value) = self.wobbles {
            params.wobbles = value;
        }
        if let Some(value) = self.no_wobbles {
            params.no_wobbles = value;
        }
        if let Some(value) = self.deviation {
            params.deviation = value;
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.turn_rate.hash(hasher);
        self.speed.hash(hasher);
        self.climb.map(f32::to_bits).hash(hasher);
        self.crash.map(f32::to_bits).hash(hasher);
        self.height.hash(hasher);
        self.accel.map(f32::to_bits).hash(hasher);
        self.wobbles.map(f32::to_bits).hash(hasher);
        self.no_wobbles.hash(hasher);
        self.deviation.hash(hasher);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn test_parse_jumpjet_defaults() {
        let ini = IniFile::from_str("[RTNK]\nJumpJet=yes\n");
        let section = ini.section("RTNK").unwrap();
        let params = JumpjetParams::from_ini_section(section);

        assert_eq!(params.turn_rate, 4);
        assert_eq!(params.speed, SimFixed::from_num(14));
        assert_eq!(params.climb, 5.0);
        assert_eq!(params.crash, 5.0);
        assert_eq!(params.height, 500);
        assert_eq!(params.accel, 2.0);
        assert!((params.wobbles - 0.15).abs() < 0.01);
        assert_eq!(params.deviation, 40);
        assert!(!params.no_wobbles);
    }

    #[test]
    fn miscased_turn_rate_and_accel_are_not_read() {
        let ini =
            IniFile::from_str("[ZEP]\nJumpJetTurnRate=2\nJumpJetAccel=10\nJumpjetHeight=750\n");
        let section = ini.section("ZEP").unwrap();
        let params = JumpjetParams::from_ini_section(section);

        assert_eq!(
            params.turn_rate, 4,
            "`JumpJetTurnRate=` is invisible to gamemd; the constructor's 4 stands"
        );
        assert_eq!(
            params.accel, 2.0,
            "`JumpJetAccel=` is invisible to gamemd; the constructor's 2.0 stands"
        );

        assert_eq!(params.height, 750);
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn warhead_jumpjet_overrides_read() {
        let ini = IniFile::from_str(
            "[WH]\nJumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
             JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
             JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n\
             [EMPTY]\nKeep=1\n\
             [RESET]\nKeep=1\nJumpjetSpeed=<default>\n",
        );
        let overrides = JumpjetOverride::from_section(ini.section("WH").unwrap());
        assert_eq!(overrides.turn_rate, Some(9));
        assert_eq!(overrides.speed, Some(33));
        assert_eq!(overrides.climb, Some(7.5));
        assert_eq!(overrides.crash, Some(11.0));
        assert_eq!(overrides.height, Some(900));
        assert_eq!(overrides.accel, Some(3.5));
        assert_eq!(overrides.wobbles, Some(0.5));
        assert_eq!(overrides.no_wobbles, Some(true));
        assert_eq!(overrides.deviation, Some(77));

        assert_eq!(
            JumpjetOverride::from_section(ini.section("EMPTY").unwrap()),
            JumpjetOverride::default()
        );
        assert_eq!(
            JumpjetOverride::from_section(ini.section("RESET").unwrap()).speed,
            None
        );
    }
}
