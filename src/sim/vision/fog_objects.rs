use serde::{Deserialize, Serialize};

use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FoggedDrawKind {
    Building,
    Animation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FoggedDrawRecord {
    pub kind: FoggedDrawKind,
    pub type_ref: InternedId,
    pub frame: i32,
    pub no_zshape: bool,
    pub z_adjust: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrozenBuilding {
    pub owner: InternedId,
    pub location: DriveCoord,
    pub level: i32,
    pub visible: bool,
    pub records: Vec<FoggedDrawRecord>,
}
