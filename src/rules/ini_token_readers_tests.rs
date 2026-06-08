use super::ini_parser::IniSection;
use super::ini_value::{crt_atoi, strtok};

#[derive(Debug, serde::Deserialize)]
struct Native {
    atoi: Vec<AtoiRow>,
    strtok: Vec<StrtokRow>,
    read_string: Vec<ReadStringRow>,
    read_int: Vec<ReadIntRow>,
    read_bool: Vec<ReadBoolRow>,
}

#[derive(Debug, serde::Deserialize)]
struct AtoiRow {
    raw: String,
    output: i32,
}

#[derive(Debug, serde::Deserialize)]
struct StrtokRow {
    raw: String,
    tokens: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
struct ReadStringRow {
    raw: Option<String>,
    default: String,
    capacity: usize,
    output: String,

    length: usize,
}

#[derive(Debug, serde::Deserialize)]
struct ReadIntRow {
    raw: Option<String>,
    default: i32,
    output: i32,
}

#[derive(Debug, serde::Deserialize)]
struct ReadBoolRow {
    raw: Option<String>,
    default: bool,
    output: bool,
}

fn section(raw: Option<&str>) -> IniSection {
    let mut section = IniSection::new("TEST".to_string());
    if let Some(raw) = raw {
        section.set("Key", raw);
    }
    section
}
