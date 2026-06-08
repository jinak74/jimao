use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::map::source::LoadedMapSource;
use crate::rules::ruleset::RuleSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScenarioContent {
    pub(crate) simulation: [u8; 32],
    pub(crate) map: [u8; 32],
    pub(crate) effective_map: [u8; 32],
    pub(crate) terrain: [u8; 32],
    pub(crate) rules: u64,
    pub(crate) team_ai: [u8; 32],
    pub(crate) extensions: [u8; 32],
}

#[derive(Debug, Error)]
pub(crate) enum ScenarioContentError {
    #[error("scenario has no fixed map content digest")]
    MapIdentity,
    #[error("scenario has no effective content receipt")]
    MissingContentInputs,
}

impl ScenarioContent {
    pub(crate) const BUILD_IDENTITY: [u8; 32] =
        include!(concat!(env!("OUT_DIR"), "/jol_simulation_identity.rs"));

    pub(crate) fn from_resources(
        source: &LoadedMapSource,
        rules: &RuleSet,
    ) -> Result<Self, ScenarioContentError> {
        let inputs = rules
            .scenario_content_inputs()
            .ok_or(ScenarioContentError::MissingContentInputs)?;
        Ok(Self {
            simulation: Self::BUILD_IDENTITY,
            map: Self::map_digest(source)?,
            effective_map: inputs.effective_map,
            terrain: inputs.terrain,
            rules: rules.simulation_config_hash(),
            team_ai: inputs.team_ai,
            // Keep stock replay receipts compatible with the original wire field.
            extensions: [
                0x2d, 0x13, 0x26, 0xfc, 0x16, 0x72, 0xcf, 0x71,
                0x03, 0xbd, 0xaa, 0x58, 0x3a, 0x2a, 0xf0, 0x46,
                0xea, 0x2e, 0xb6, 0x4e, 0x0d, 0x3c, 0x6d, 0x17,
                0x5a, 0xf4, 0xdf, 0x63, 0xcb, 0xda, 0x0a, 0x5c,
            ],
        })
    }

    pub(crate) fn map_digest(source: &LoadedMapSource) -> Result<[u8; 32], ScenarioContentError> {
        let (_, source) = source
            .physical_identity()
            .ok_or(ScenarioContentError::MapIdentity)?;
        if source.len() != 64 || !source.is_ascii() {
            return Err(ScenarioContentError::MapIdentity);
        }
        let mut map = [0; 32];
        for (index, byte) in map.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&source[index * 2..index * 2 + 2], 16)
                .map_err(|_| ScenarioContentError::MapIdentity)?;
        }
        Ok(map)
    }

    pub(crate) fn differing_resource(&self, other: &Self) -> Option<&'static str> {
        [
            (self.map != other.map, "map file"),
            (self.effective_map != other.effective_map, "effective map"),
            (self.terrain != other.terrain, "terrain"),
            (self.rules != other.rules, "rules"),
            (self.team_ai != other.team_ai, "team AI"),
            (self.extensions != other.extensions, "simulation options"),
        ]
        .into_iter()
        .find_map(|(differs, name)| differs.then_some(name))
    }
}
