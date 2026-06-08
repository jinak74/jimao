use super::queue_scatter_orders;
use crate::audio::events::GameSoundEvent;
use crate::rules::{area_guard_tests as native, retail_ini_fixture};
use crate::sim::command::{Command, CommandRecord, ScatterRecord};
use serde_json::Value;
