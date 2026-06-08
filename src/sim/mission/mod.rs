pub(crate) mod authority;
pub(crate) mod capture;
pub(crate) mod concrete_effects;
pub(crate) mod eaten;
pub(crate) mod enter;
pub mod control;
pub(crate) mod leaf;
pub(crate) mod mega_mission;
pub(crate) mod readiness;
pub(crate) mod rescue;
pub mod retask;
pub mod state;
pub mod timer;
pub mod verb;

pub use crate::rules::mission_data::{MISSION_COUNT, MissionType};
pub use control::{MissionControl, MissionControlEntry};
pub(crate) use leaf::MissionLeafState;
pub use state::{MissionCom, MissionId};
pub use timer::{MissionDispatchTimer, MissionTimer};

pub(crate) const MISSION_STUB_FRAMES: i32 = 450;
