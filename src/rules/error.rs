use thiserror::Error;

#[derive(Debug, Error)]
pub enum RulesError {
    #[error("map Terrain factory requires the current scenario Rules owner")]
    MissingScenarioRegistry,

    #[error("Invalid saved Rules state: {0}")]
    InvalidSavedState(&'static str),

    #[error(
        "[{type_id}] Foundation=Custom is out of range in its art: Foundation.X and \
         Foundation.Y must lie in 0 to 65535, and FoundationOutline.Length at most 1048576"
    )]
    InvalidFoundation { type_id: String },

    #[error("LANGRULE.INI failed its Digest check")]
    LangRuleDigestRejected,

    #[error("{0}")]
    UnsupportedScenario(String),

    #[error("INI data is not valid UTF-8: {0}")]
    InvalidUtf8(#[from] std::str::Utf8Error),

    #[error("Invalid value for [{section}] {key}: expected {expected}, got '{value}'")]
    InvalidValue {
        section: String,
        key: String,
        expected: String,
        value: String,
    },
}
