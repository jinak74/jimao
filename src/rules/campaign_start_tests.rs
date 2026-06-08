use serde_json::Value;

use super::campaigns::{CampaignDefinition, CampaignRegistry};
use super::ini_parser::IniFile;
use super::movies::MovieRegistry;

fn assert_campaign(actual: &CampaignDefinition, expected: &Value) {
    assert_eq!(actual.id(), expected["id"].as_str().unwrap());
    assert_eq!(actual.cd(), expected["cd"].as_i64().unwrap() as i32);
    assert_eq!(actual.scenario(), expected["scenario"].as_str().unwrap());
    assert_eq!(
        actual.final_movie(),
        expected["final_movie"].as_i64().unwrap() as i32
    );
}

fn assert_movies(actual: &MovieRegistry, expected: &Value) {
    let names = expected.as_array().unwrap();
    for (index, name) in names.iter().enumerate() {
        assert_eq!(actual.name(index as i32), name.as_str());
    }
    assert_eq!(actual.name(-1), None);
    assert_eq!(actual.name(names.len() as i32), None);
}
