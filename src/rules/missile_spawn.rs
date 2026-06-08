use crate::rules::ini_parser::{IniFile, IniSection};
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

mod ctor {
    use crate::util::native_x87::NativeF32Bits;

    pub const ZERO: NativeF32Bits = NativeF32Bits::POSITIVE_ZERO;
    pub const ONE: NativeF32Bits = NativeF32Bits::ONE;

    pub const TURN_RATE: NativeF32Bits = NativeF32Bits::from_bits(0x3D4C_CCCD);

    pub const ACCELERATION: NativeF32Bits = NativeF32Bits::from_bits(0x3ECC_CCCD);

    pub const CMISL_ACCELERATION: NativeF32Bits = NativeF32Bits::from_bits(0x3F19_999A);
    pub const ALTITUDE: i32 = 0x300;
    pub const RAISE_RATE: i32 = 1;
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum MissileFamily {

    V3Rocket,

    DMisl,

    CMisl,
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub struct MissileSpawnParams {

    pub type_name: String,

    pub pause_frames: i32,

    pub tilt_frames: i32,

    pub pitch_initial: NativeF32Bits,

    pub pitch_final: NativeF32Bits,

    pub turn_rate: NativeF32Bits,

    pub raise_rate: i32,

    pub acceleration: NativeF32Bits,

    pub altitude: i32,

    pub damage: i32,

    pub elite_damage: i32,

    pub body_length: i32,

    pub lazy_curve: bool,

    pub warhead: String,

    pub elite_warhead: String,
}

impl MissileSpawnParams {

    pub fn damage_for(&self, elite: bool) -> i32 {
        if elite {
            self.elite_damage
        } else {
            self.damage
        }
    }

    pub fn warhead_for(&self, elite: bool) -> &str {
        if elite {
            &self.elite_warhead
        } else {
            &self.warhead
        }
    }

    fn seeded(
        pause_frames: i32,
        tilt_frames: i32,
        pitch_initial: NativeF32Bits,
        turn_rate: NativeF32Bits,
        acceleration: NativeF32Bits,
        damage: i32,
        body_length: i32,
        lazy_curve: bool,
    ) -> Self {
        Self {
            type_name: String::new(),
            pause_frames,
            tilt_frames,
            pitch_initial,
            pitch_final: ctor::ONE,
            turn_rate,
            raise_rate: ctor::RAISE_RATE,
            acceleration,
            altitude: ctor::ALTITUDE,
            damage,
            elite_damage: damage,
            body_length,
            lazy_curve,
            warhead: String::new(),
            elite_warhead: String::new(),
        }
    }

    fn read_general(
        &mut self,
        general: &IniSection,
        prefix: &str,
        acceleration_default: NativeF32Bits,
    ) {
        let key = |suffix: &str| format!("{prefix}{suffix}");
        self.pause_frames = general.read_int(&key("PauseFrames"), self.pause_frames);
        self.tilt_frames = general.read_int(&key("TiltFrames"), self.tilt_frames);
        self.pitch_initial = general.read_double_to_float(&key("PitchInitial"), self.pitch_initial);
        self.pitch_final = general.read_double_to_float(&key("PitchFinal"), self.pitch_final);
        self.turn_rate = general.read_double_to_float(&key("TurnRate"), self.turn_rate);

        self.raise_rate =
            general.read_double_with(&key("RaiseRate"), self.raise_rate, |_, value| {

                X87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits()))
                    .map(X87Chop53::ftol_i32_low_masked)
                    .unwrap_or(0)
            });
        self.acceleration =
            general.read_double_to_float(&key("Acceleration"), acceleration_default);
        self.altitude = general.read_int(&key("Altitude"), self.altitude);
        self.damage = general.read_int(&key("Damage"), self.damage);
        self.elite_damage = general.read_int(&key("EliteDamage"), self.elite_damage);
        self.body_length = general.read_int(&key("BodyLength"), self.body_length);
        self.lazy_curve = general.read_bool(&key("LazyCurve"), self.lazy_curve);

    }

    pub(crate) fn ares_custom(type_name: &str) -> Self {
        let zero = NativeF32Bits::POSITIVE_ZERO;
        Self {
            type_name: type_name.to_owned(),
            pause_frames: 0,
            tilt_frames: 0,
            pitch_initial: zero,
            pitch_final: zero,
            turn_rate: zero,
            raise_rate: 0,
            acceleration: zero,
            altitude: 0,
            damage: 0,
            elite_damage: 0,
            body_length: 0,
            lazy_curve: false,
            warhead: String::new(),
            elite_warhead: String::new(),
        }
    }

    pub(crate) fn read_ares(&mut self, section: &IniSection, prefix: &str) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let key = |suffix: &str| format!("{prefix}.{suffix}");
        self.pause_frames = section.read_ares_int(&key("PauseFrames"), self.pause_frames);
        self.tilt_frames = section.read_ares_int(&key("TiltFrames"), self.tilt_frames);
        self.pitch_initial = section.read_ares_float_bits(&key("PitchInitial"), self.pitch_initial);
        self.pitch_final = section.read_ares_float_bits(&key("PitchFinal"), self.pitch_final);
        self.turn_rate = section.read_ares_float_bits(&key("TurnRate"), self.turn_rate);

        if let Some(raise) = section.read_ares_nullable_double_bits(&key("RaiseRate"), None) {
            use crate::util::native_x87::MaskedX87Chop53;
            let raise = MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(raise));
            self.raise_rate =
                MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::load_f32(raise));
        }
        self.acceleration = section.read_ares_float_bits(&key("Acceleration"), self.acceleration);
        self.altitude = section.read_ares_int(&key("Altitude"), self.altitude);
        self.damage = section.read_ares_int(&key("Damage"), self.damage);
        self.elite_damage = section.read_ares_int(&key("EliteDamage"), self.elite_damage);
        self.body_length = section.read_ares_int(&key("BodyLength"), self.body_length);
        self.lazy_curve = section.read_ares_bool(&key("LazyCurve"), self.lazy_curve);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RocketTypeExt<'a> {
    pub takeoff_anim: Option<&'a str>,
    pub trailer_anim: Option<&'a str>,
    pub trailer_separation: i32,

    pub weapons: [Option<&'a str>; 2],
}

impl RocketTypeExt<'static> {

    pub const STOCK: Self = Self {
        takeoff_anim: Some(crate::rules::effect_asset_catalog::ROCKET_TAKEOFF_ANIM),
        trailer_anim: Some(crate::rules::effect_asset_catalog::ROCKET_TRAIL_ANIM),
        trailer_separation: 3,
        weapons: [None, None],
    };
}

impl RocketTypeExt<'_> {

    pub fn weapon(&self, elite: bool) -> Option<&str> {
        self.weapons[usize::from(elite)]
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub struct MissileSpawnRules {
    pub v3: MissileSpawnParams,
    pub dmisl: MissileSpawnParams,
    pub cmisl: MissileSpawnParams,
}

impl Default for MissileSpawnRules {
    fn default() -> Self {
        use ctor::*;
        Self {
            v3: MissileSpawnParams::seeded(0, 60, ZERO, TURN_RATE, ACCELERATION, 1000, 0x100, true),
            dmisl: MissileSpawnParams::seeded(
                10,
                60,
                ZERO,
                TURN_RATE,
                ACCELERATION,
                1000,
                0x80,
                false,
            ),
            cmisl: MissileSpawnParams::seeded(
                10,
                0x1E,
                ONE,
                ONE,
                CMISL_ACCELERATION,
                500,
                0x80,
                false,
            ),
        }
    }
}

impl MissileSpawnRules {

    pub fn apply_pass(&mut self, ini: &IniFile) {
        if let Some(general) = ini.section("General") {
            self.read_general(general);
        }
    }

    fn read_general(&mut self, general: &IniSection) {
        let v3_acceleration = self.v3.acceleration;
        self.v3.read_general(general, "V3Rocket", v3_acceleration);
        let dmisl_acceleration = self.dmisl.acceleration;
        self.dmisl
            .read_general(general, "DMisl", dmisl_acceleration);
        let cmisl_acceleration_default = self.dmisl.acceleration;
        self.cmisl
            .read_general(general, "CMisl", cmisl_acceleration_default);
    }

    pub(crate) fn set_type(&mut self, family: MissileFamily, type_name: Option<String>) {
        let block = match family {
            MissileFamily::V3Rocket => &mut self.v3,
            MissileFamily::DMisl => &mut self.dmisl,
            MissileFamily::CMisl => &mut self.cmisl,
        };
        block.type_name = type_name.unwrap_or_default();
    }

    pub(crate) fn read_warheads(
        &mut self,
        mut resolve: impl FnMut(&str) -> Option<Option<String>>,
    ) {
        let mut read = |key: &str, default: &str| {
            resolve(key).map_or_else(|| default.to_owned(), Option::unwrap_or_default)
        };
        self.v3.warhead = read("V3Warhead", &self.v3.warhead);
        self.dmisl.warhead = read("DMislWarhead", &self.dmisl.warhead);
        self.v3.elite_warhead = read("V3EliteWarhead", &self.v3.warhead);
        self.dmisl.elite_warhead = read("DMislEliteWarhead", &self.dmisl.warhead);
        self.cmisl.warhead = read("CMislWarhead", &self.cmisl.warhead);
        self.cmisl.elite_warhead = read("CMislEliteWarhead", &self.cmisl.warhead);
    }

    pub(crate) fn without_type_references(mut self) -> Self {
        for block in [&mut self.v3, &mut self.dmisl, &mut self.cmisl] {
            block.type_name.clear();
            block.warhead.clear();
            block.elite_warhead.clear();
        }
        self
    }

    pub fn family_of(&self, type_name: &str) -> Option<MissileFamily> {
        if type_name.eq_ignore_ascii_case(&self.v3.type_name) {
            Some(MissileFamily::V3Rocket)
        } else if type_name.eq_ignore_ascii_case(&self.dmisl.type_name) {
            Some(MissileFamily::DMisl)
        } else if type_name.eq_ignore_ascii_case(&self.cmisl.type_name) {
            Some(MissileFamily::CMisl)
        } else {
            None
        }
    }

    pub fn rocket_family(&self, type_name: &str) -> MissileFamily {
        if type_name.eq_ignore_ascii_case(&self.v3.type_name) {
            MissileFamily::V3Rocket
        } else if type_name.eq_ignore_ascii_case(&self.cmisl.type_name) {
            MissileFamily::CMisl
        } else {
            MissileFamily::DMisl
        }
    }

    pub fn rocket_block(&self, type_name: &str) -> (&MissileSpawnParams, bool) {
        let block = self.params(self.rocket_family(type_name));
        (
            block,
            block.type_name.eq_ignore_ascii_case(&self.cmisl.type_name),
        )
    }

    pub fn params(&self, family: MissileFamily) -> &MissileSpawnParams {
        match family {
            MissileFamily::V3Rocket => &self.v3,
            MissileFamily::DMisl => &self.dmisl,
            MissileFamily::CMisl => &self.cmisl,
        }
    }

    pub fn kamikaze_wait_frames(&self, family: MissileFamily) -> u32 {
        let block = if family == MissileFamily::V3Rocket {
            &self.v3
        } else {
            &self.dmisl
        };
        block.tilt_frames.wrapping_add(block.pause_frames).max(0) as u32
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    fn parse_layers(layers: &[&str]) -> MissileSpawnRules {
        let mut stack = RulesLayerStack::new(IniFile::from_str(layers[0]));
        for layer in &layers[1..] {
            stack.push(RulesLayerKind::Scenario, IniFile::from_str(layer));
        }
        stack.process().unwrap().missile_spawn().clone()
    }

    fn parse(text: &str) -> MissileSpawnRules {
        parse_layers(&[text])
    }

    #[test]
    fn constructor_seeds_every_block() {
        let rules = MissileSpawnRules::default();
        assert_eq!(rules.family_of("V3ROCKET"), None);
        let v3 = &rules.v3;
        assert_eq!((v3.pause_frames, v3.tilt_frames), (0, 60));
        assert_eq!(v3.pitch_initial.bits(), 0);
        assert_eq!(v3.pitch_final.bits(), 0x3F80_0000);
        assert_eq!(v3.turn_rate.bits(), 0x3D4C_CCCD);
        assert_eq!(v3.raise_rate, 1);
        assert_eq!(v3.acceleration.bits(), 0x3ECC_CCCD);
        assert_eq!((v3.altitude, v3.damage, v3.elite_damage), (768, 1000, 1000));
        assert_eq!((v3.body_length, v3.lazy_curve), (256, true));
        let dmisl = &rules.dmisl;
        assert_eq!((dmisl.pause_frames, dmisl.tilt_frames), (10, 60));
        assert_eq!((dmisl.body_length, dmisl.lazy_curve), (128, false));
        let cmisl = &rules.cmisl;
        assert_eq!((cmisl.pause_frames, cmisl.tilt_frames), (10, 30));
        assert_eq!(cmisl.pitch_initial.bits(), 0x3F80_0000);
        assert_eq!(cmisl.turn_rate.bits(), 0x3F80_0000);
        assert_eq!(cmisl.acceleration.bits(), 0x3F19_999A);
        assert_eq!(
            (cmisl.damage, cmisl.elite_damage, cmisl.body_length),
            (500, 500, 128)
        );
    }

    #[test]
    fn parses_general_and_combat_damage() {
        let rules = parse(
            "[General]\n\
             V3RocketType=V3ROCKET\n\
             V3RocketPauseFrames=0\n\
             V3RocketTiltFrames=60\n\
             V3RocketPitchInitial=0.21\n\
             V3RocketRaiseRate=2.9\n\
             V3RocketDamage=200\n\
             V3RocketEliteDamage=400\n\
             V3RocketLazyCurve=no\n\
             DMislType=DMISL\n\
             DMislPauseFrames=20\n\
             DMislDamage=300\n\
             CMislType=CMISL\n\
             \n\
             [CombatDamage]\n\
             V3Warhead=V3WH\n\
             V3EliteWarhead=V3EWH\n\
             DMislWarhead=DMISLWH\n",
        );
        assert_eq!(rules.v3.damage, 200);
        assert_eq!(rules.v3.damage_for(true), 400);
        assert_eq!(rules.v3.warhead_for(false), "V3WH");
        assert_eq!(rules.v3.warhead_for(true), "V3EWH");

        assert_eq!(rules.v3.pitch_initial.bits(), 0x3E57_0A3D);

        assert_eq!(rules.v3.raise_rate, 2);
        assert!(!rules.v3.lazy_curve);
        assert_eq!(rules.dmisl.pause_frames, 20);
        assert_eq!(rules.dmisl.warhead, "DMISLWH");
        assert_eq!(rules.family_of("dmisl"), Some(MissileFamily::DMisl));
        assert_eq!(rules.rocket_family("CMISL"), MissileFamily::CMisl);
        assert_eq!(rules.rocket_family("SOMETHING"), MissileFamily::DMisl);
    }

    #[test]
    fn kamikaze_wait_reads_v3_or_dmisl_frames() {
        let rules = parse(
            "[General]\n\
             V3RocketPauseFrames=0\n\
             V3RocketTiltFrames=60\n\
             DMislPauseFrames=20\n\
             DMislTiltFrames=60\n\
             CMislPauseFrames=20\n\
             CMislTiltFrames=100\n",
        );
        assert_eq!(rules.kamikaze_wait_frames(MissileFamily::V3Rocket), 60);
        assert_eq!(rules.kamikaze_wait_frames(MissileFamily::DMisl), 80);
        assert_eq!(rules.kamikaze_wait_frames(MissileFamily::CMisl), 80);

        assert_eq!(rules.cmisl.tilt_frames, 100);
    }

    #[test]
    fn cmisl_acceleration_falls_back_to_dmisl_in_every_general_pass() {
        let mut rules = parse(
            "[General]\n\
             DMislAcceleration=0.8\n\
             CMislAcceleration=1.0\n",
        );
        assert_eq!(rules.cmisl.acceleration.bits(), 0x3F80_0000);

        rules.apply_pass(&IniFile::from_str("[General]\nDMislAcceleration=2.0\n"));
        assert_eq!(rules.dmisl.acceleration.bits(), 0x4000_0000);
        assert_eq!(rules.cmisl.acceleration.bits(), 0x4000_0000);

        rules.apply_pass(&IniFile::from_str("[Basic]\nName=x\n"));
        assert_eq!(rules.cmisl.acceleration.bits(), 0x4000_0000);
    }

    #[test]
    fn elite_warheads_default_to_the_pass_normal_warhead() {
        let first = "[CombatDamage]\n\
             V3Warhead=V3WH\n\
             V3EliteWarhead=V3EWH\n\
             CMislWarhead=CMISLWH\n";
        let rules = parse(first);
        assert_eq!(rules.v3.elite_warhead, "V3EWH");
        assert_eq!(rules.cmisl.elite_warhead, "CMISLWH");
        let rules = parse_layers(&[first, "[CombatDamage]\nC4Delay=0.03\n"]);
        assert_eq!(rules.v3.warhead, "V3WH");
        assert_eq!(rules.v3.elite_warhead, "V3WH");
    }

    #[test]
    fn custom_type_names_reroute_the_family_test() {
        let rules = parse("[General]\nV3RocketType=MYROCKET\n");
        assert_eq!(rules.family_of("MYROCKET"), Some(MissileFamily::V3Rocket));
        assert_eq!(rules.family_of("V3ROCKET"), None);
    }
}
