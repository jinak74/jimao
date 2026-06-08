pub use crate::rules::mission_data::{MissionControl, MissionControlEntry};

use super::{MissionCom, MissionId};
use crate::rules::ruleset::RuleSet;

pub(crate) fn current_control<'a>(
    rules: &'a RuleSet,
    mission: &MissionCom,
) -> Option<&'a MissionControlEntry> {
    mission
        .current()
        .known()
        .and_then(|mission| rules.mission_control.entry(mission))
}

pub(crate) fn mission_recruitable(rules: &RuleSet, mission: MissionId) -> bool {
    if mission == MissionId::NONE {
        return true;
    }
    mission
        .known()
        .and_then(|mission| rules.mission_control.entry(mission))
        .is_some_and(|entry| entry.recruitable)
}
