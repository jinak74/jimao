use super::*;
use crate::map::resolved_terrain::{install_bridge_query_test_catalog, test_flat_cell, test_grid};
use crate::sim::bridge_state::BridgeRecordKind;
use serde_json::Value;
use std::collections::BTreeMap;

fn point(value: &Value) -> (i16, i16) {
    (
        value[0].as_i64().unwrap() as i16,
        value[1].as_i64().unwrap() as i16,
    )
}
