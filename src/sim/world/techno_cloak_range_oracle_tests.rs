use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::combat::TargetKind;
use crate::sim::combat::in_range::techno_can_fire_at_target;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::sim_state_access::rng_state;
use serde_json::{Value, json};

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed dword")).unwrap()
}
