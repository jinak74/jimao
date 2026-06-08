use serde::{Deserialize, Serialize};

use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::{InternKey, InternedId};

#[cfg(any(test, feature = "test-support"))]
pub const STARTING_CREDITS: i32 = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionFactoryVisit {
    pub type_id: InternedId,
    pub category: ProductionCategory,
    pub construction_order: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueueItemView {
    pub type_id: InternedId,
    pub display_name: String,
    pub queue_category: ProductionCategory,
    pub state: BuildQueueState,

    #[cfg(any(test, feature = "test-support"))]
    pub progress: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReadyBuildingView {
    pub type_id: InternedId,
    pub display_name: String,
    pub queue_category: ProductionCategory,
}

#[derive(Debug, Clone)]
pub struct BuildingPlacementPreview {
    pub rx: u16,
    pub ry: u16,
    pub width: u16,
    pub height: u16,
    pub valid: bool,

    pub in_build_area: bool,
    pub foundation_visible: bool,
    pub reason: Option<BuildingPlacementError>,

    pub cells: Vec<BuildingPlacementCell>,

    pub wall_autofill_cells: Vec<BuildingPlacementCell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingPlacementCell {
    pub coord: (u16, u16),
    pub valid: bool,
    pub level: i8,
    pub slope: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildDisabledReason {

    NoFactory,

    CannotBuild,

    NoReadyFactory,

    AtBuildLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildingPlacementError {
    NotReady,
    NotBuilding,
    BlockedTerrain,
    OverlapsStructure,
    OutOfBuildArea,
}

#[derive(Debug, Clone, Copy)]
pub enum ProductionPlacement<'a> {
    Building {
        type_id: InternKey<'a>,
        cell: (u16, u16),
    },
    Mobile {
        category: ProductionCategory,
    },

    Selected {
        selection: ProductionSelection,
        cell: (u16, u16),
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionSelection {
    pub rtti: i32,
    pub type_index: i32,
    pub naval: bool,
}

impl ProductionSelection {

    pub fn for_type(rules: &RuleSet, object: &ObjectType) -> Option<Self> {
        let rtti = match object.category {
            ObjectCategory::Building => 7,
            ObjectCategory::Infantry => 16,
            ObjectCategory::Vehicle => 40,
            ObjectCategory::Aircraft => 3,
        };
        Some(Self {
            rtti,
            type_index: rules.type_array_index(object.category, &object.id)?,
            naval: object.naval,
        })
    }

    pub(crate) fn object_rtti(self) -> i32 {
        match self.rtti {
            7 => 6,
            16 => 15,
            40 => 1,
            3 => 2,
            other => other,
        }
    }

    pub(crate) fn object_type(self, rules: &RuleSet) -> Option<&ObjectType> {
        let category = match FactoryType::for_production_rtti(self.rtti)? {
            FactoryType::BuildingType => ObjectCategory::Building,
            FactoryType::InfantryType => ObjectCategory::Infantry,
            FactoryType::UnitType => ObjectCategory::Vehicle,
            FactoryType::AircraftType => ObjectCategory::Aircraft,
        };
        rules.type_array_at(category, self.type_index)
    }

    pub(crate) fn category(self, rules: &RuleSet) -> Option<ProductionCategory> {
        Some(match FactoryType::for_production_rtti(self.rtti)? {
            FactoryType::BuildingType => {
                let combat = self.type_index >= 0
                    && self.object_type(rules)?.build_cat
                        == Some(crate::rules::object_type::BuildCategory::Combat);
                if combat {
                    ProductionCategory::Defense
                } else {
                    ProductionCategory::Building
                }
            }
            FactoryType::InfantryType => ProductionCategory::Infantry,
            FactoryType::UnitType if self.naval => ProductionCategory::Ship,
            FactoryType::UnitType => ProductionCategory::Vehicle,
            FactoryType::AircraftType => ProductionCategory::Aircraft,
        })
    }
}

impl BuildingPlacementError {
    pub fn label(&self) -> &'static str {
        match self {
            Self::NotReady => "Not ready for placement",
            Self::NotBuilding => "Not a building",
            Self::BlockedTerrain => "Blocked terrain",
            Self::OverlapsStructure => "Overlaps structure",
            Self::OutOfBuildArea => "Outside build radius",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum ProductionCategory {

    #[default]
    Building,
    Defense,
    Infantry,
    Vehicle,
    Aircraft,

    Ship,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuildQueueState {
    Queued,
    Building,
    Paused,
    Done,
}

impl ProductionCategory {

    pub(crate) fn object_category(self) -> ObjectCategory {
        match self {
            Self::Building | Self::Defense => ObjectCategory::Building,
            Self::Infantry => ObjectCategory::Infantry,
            Self::Vehicle | Self::Ship => ObjectCategory::Vehicle,
            Self::Aircraft => ObjectCategory::Aircraft,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Building => "Building",
            Self::Defense => "Defense",
            Self::Infantry => "Infantry",
            Self::Vehicle => "Vehicle",
            Self::Aircraft => "Aircraft",
            Self::Ship => "Ship",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildOption {
    pub type_id: InternedId,

    pub cost: i32,
    pub object_category: ObjectCategory,
    pub queue_category: ProductionCategory,
    pub enabled: bool,

    pub at_build_limit: bool,
    pub reason: Option<BuildDisabledReason>,
}

impl BuildOption {

    pub fn visible_in_sidebar(&self) -> bool {
        !matches!(
            self.reason,
            Some(BuildDisabledReason::NoFactory | BuildDisabledReason::CannotBuild)
        )
    }
}
