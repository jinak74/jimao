use super::ini_parser::{IniFile, IniSection};
use super::ruleset::{GeneralRules, RuleSet};
use serde::Deserialize;

#[derive(Deserialize)]
struct Defaults {
    path_bits: String,
    blockage: i32,
}

#[derive(Deserialize)]
struct PathRow {
    raw: Option<String>,
    initial_bits: String,
    output_bits: String,
    ticks: i32,
}

#[derive(Deserialize)]
struct BlockageRow {
    raw: Option<String>,
    initial: i32,
    output: i32,
}

#[derive(Deserialize)]
struct Conversion {
    bits: String,
    ticks: i32,
}

#[derive(Deserialize)]
struct Corpus {
    defaults: Defaults,
    path_delay: Vec<PathRow>,
    blockage_path_delay: Vec<BlockageRow>,
    conversion_sites: Vec<String>,
    conversions: Vec<Conversion>,
}

fn bits(value: &str) -> u64 {
    u64::from_str_radix(value, 16).unwrap()
}

fn malformed_float(raw: Option<&str>) -> bool {
    matches!(raw, Some("" | "nan" | "inf" | "junk"))
}
