#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct HunterSeekerSettings {
    pub unit_type: Option<String>,
    pub buildings: Vec<String>,
    pub max_count: i32,
    pub random_only: bool,
}

impl Default for HunterSeekerSettings {
    fn default() -> Self {
        Self {
            unit_type: None,
            buildings: Vec::new(),
            max_count: 1,
            random_only: false,
        }
    }
}
