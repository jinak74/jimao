use super::*;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::object_type::ObjectType;
use crate::rules::retail_ini_fixture;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::components::NavigationState;
use crate::sim::intern::StringInterner;
use serde_json::Value;

fn stored_bits(value: &Value) -> NativeF64Bits {
    let raw = value.as_str().unwrap();
    let mut bytes = [0; 8];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16).unwrap();
    }
    NativeF64Bits::from_bits(u64::from_le_bytes(bytes))
}
