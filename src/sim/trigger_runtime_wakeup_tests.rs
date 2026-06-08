use super::*;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::mission::MissionId;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::trigger_runtime::lifecycle::construct_trigger_tag;
use crate::sim::world::house_by_country_index;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;
use crate::util::save_codec;

fn int(value: &serde_json::Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}
