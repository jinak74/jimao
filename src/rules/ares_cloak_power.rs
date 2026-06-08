use crate::rules::ini_parser::{IniFile, IniSection};
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct CloakPowerTypeRules {
    radar_jam_radius: i32,

    powered_by: Vec<String>,
    cloak_powered: bool,
    cloak_deployed: bool,
    cloak_stages: Option<i32>,
    sensor_array_warn: bool,
}

impl Default for CloakPowerTypeRules {
    fn default() -> Self {

        Self {
            radar_jam_radius: 0,
            powered_by: Vec::new(),
            cloak_powered: false,
            cloak_deployed: false,
            cloak_stages: None,
            sensor_array_warn: true,
        }
    }
}

impl CloakPowerTypeRules {

    pub(crate) fn read_pass(&mut self, section: &IniSection, powered_by: Option<Vec<String>>) {
        let _ares = crate::rules::ares_switch::ares_reads();

        self.radar_jam_radius = section.read_ares_int("RadarJamRadius", self.radar_jam_radius);
        if let Some(powered_by) = powered_by {
            self.powered_by = powered_by;
        }

        self.cloak_powered = section.read_ares_bool("Cloakable.Powered", self.cloak_powered);
        self.cloak_deployed = section.read_ares_bool("Cloakable.Deployed", self.cloak_deployed);
        self.cloak_stages = section.read_ares_nullable_int("Cloakable.Stages", self.cloak_stages);
        self.sensor_array_warn = section.read_ares_bool("SensorArray.Warn", self.sensor_array_warn);
    }

    pub(crate) fn radar_jam_radius(&self) -> i32 {
        self.radar_jam_radius
    }

    pub(crate) fn powered_by(&self) -> &[String] {
        &self.powered_by
    }

    pub(crate) fn cloak_powered(&self) -> bool {
        self.cloak_powered
    }

    pub(crate) fn cloak_deployed(&self) -> bool {
        self.cloak_deployed
    }

    pub(crate) fn cloaking_stages(&self, general: i32) -> i32 {
        self.cloak_stages.unwrap_or(general)
    }

    pub(crate) fn sensor_array_warn(&self) -> bool {
        self.sensor_array_warn
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CloakPowerGlobalRules {
    cloak_height: Option<i32>,
    deactivate_dim: [NativeF64Bits; 3],
    speak_delay: [NativeF64Bits; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeactivateDim {
    Powered = 0,
    Emp = 1,
    Operator = 2,
}

impl Default for CloakPowerGlobalRules {
    fn default() -> Self {

        Self {
            cloak_height: None,
            deactivate_dim: [
                NativeF64Bits::from_bits(0.5f64.to_bits()),
                NativeF64Bits::from_bits(0.8f64.to_bits()),
                NativeF64Bits::from_bits(0.65f64.to_bits()),
            ],
            speak_delay: [NativeF64Bits::from_bits(0); 2],
        }
    }
}

impl CloakPowerGlobalRules {

    pub(crate) fn read_before_type_data(&mut self, pass: &IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let Some(section) = pass.section("AudioVisual") else {
            return;
        };
        for (slot, key) in [
            "DeactivateDimPowered",
            "DeactivateDimEMP",
            "DeactivateDimOperator",
        ]
        .into_iter()
        .enumerate()
        {
            self.deactivate_dim[slot] =
                section.read_ares_double_bits(key, self.deactivate_dim[slot]);
        }
        for (slot, key) in ["StealthSpeakDelay", "SubterraneanSpeakDelay"]
            .into_iter()
            .enumerate()
        {
            self.speak_delay[slot] = section.read_ares_double_bits(key, self.speak_delay[slot]);
        }
    }

    pub(crate) fn read_after_type_data(&mut self, pass: &IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(section) = pass.section("General") {
            self.cloak_height = section.read_ares_nullable_int("CloakHeight", self.cloak_height);
        }
    }

    pub(crate) fn cloak_height(&self, hover_height: i32) -> i32 {
        self.cloak_height.unwrap_or(hover_height)
    }

    pub fn deactivate_dim(&self, kind: DeactivateDim) -> f64 {
        f64::from_bits(self.deactivate_dim[kind as usize].bits())
    }
}
