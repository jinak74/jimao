use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::phobos_switch::phobos_read;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ParallelAiQueueRules {
    allow: bool,
    forbid_infantry: bool,
    forbid_vehicle: bool,
    forbid_navy: bool,
    forbid_aircraft: bool,
    forbid_building: bool,
}

impl Default for ParallelAiQueueRules {
    fn default() -> Self {
        Self {
            allow: true,
            forbid_infantry: false,
            forbid_vehicle: false,
            forbid_navy: false,
            forbid_aircraft: false,
            forbid_building: false,
        }
    }
}

impl ParallelAiQueueRules {
    pub fn from_ini(ini: &IniFile) -> Self {
        let defaults = Self::default();
        let Some(controls) = ini.section("GlobalControls") else {
            return defaults;
        };
        let forbid = |key: &str| phobos_read(|| controls.read_bool(key, false));
        Self {

            allow: controls.read_bool("AllowParallelAIQueues", defaults.allow),
            forbid_infantry: forbid("ForbidParallelAIQueues.Infantry"),
            forbid_vehicle: forbid("ForbidParallelAIQueues.Vehicle"),
            forbid_navy: forbid("ForbidParallelAIQueues.Navy"),
            forbid_aircraft: forbid("ForbidParallelAIQueues.Aircraft"),
            forbid_building: forbid("ForbidParallelAIQueues.Building"),
        }
    }

    pub const fn allows_parallel(&self) -> bool {
        self.allow
    }

    pub const fn forbids_category(&self, category: ObjectCategory, naval: bool) -> bool {
        match category {
            ObjectCategory::Infantry => self.forbid_infantry,
            ObjectCategory::Vehicle if naval => self.forbid_navy,
            ObjectCategory::Vehicle => self.forbid_vehicle,
            ObjectCategory::Aircraft => self.forbid_aircraft,
            ObjectCategory::Building => self.forbid_building,
        }
    }

    pub(crate) fn hash_into<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        b"phobos-parallel-ai-queues-v1".hash(hasher);
        self.allow.hash(hasher);
        self.forbid_infantry.hash(hasher);
        self.forbid_vehicle.hash(hasher);
        self.forbid_navy.hash(hasher);
        self.forbid_aircraft.hash(hasher);
        self.forbid_building.hash(hasher);
    }
}
