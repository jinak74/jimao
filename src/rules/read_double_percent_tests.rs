use super::ini_parser::IniFile;
use super::ini_value::parse_read_double;
use super::ruleset::RuleSet;
use serde_json::Value;

fn bits(value: &Value) -> u64 {
    u64::from_str_radix(value.as_str().unwrap(), 16).unwrap()
}
