use super::*;
use crate::map::map_file::MapFile;
use crate::rules::process_owner::NativeScenarioRulesPrefix;
use crate::sim::combat::CombatLightRequest;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::trigger_waypoint_coord;
use serde_json::{Value, json};
