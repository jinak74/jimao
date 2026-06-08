use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPowerBar {
    pub counts_surplus_output_drain: [i32; 3],
    pub cached_output: i32,
    pub cached_drain: i32,
    pub flashes_remaining: i32,
    pub flash_timer: [i32; 2],
    pub animating: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRadarEvents {
    pub events: Vec<SavedRadarEvent>,
    pub last_advanced_frame: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRadarEvent {
    pub event_type: crate::sim::radar::RadarEventType,
    pub cell: (u16, u16),
    pub radar_pixel: (i32, i32),
    pub created_frame: u64,
    pub radius: u32,
    pub rotation: u32,
    pub rotation_speed: u32,
    pub fade: u32,
    pub fade_speed: u32,
    pub expanding: bool,
    pub needs_draw: bool,
    pub phase_started_frame: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRadarHousing {
    pub phase: SavedRadarPhase,
    pub frame: u8,

    pub timer: [i32; 2],
    pub movie: Option<SavedRadarMovie>,

    pub available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedRadarPhase {
    Offline,
    Opening,
    Online,
    Closing,
    MovieOpening,
    MovieRestoring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedRadarMovie {
    WaitAnnouncement,
    WaitStreams,
    Playback,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLocalView {

    view_bookmarks: [[u16; 2]; 4],
    selection_order: Vec<u64>,

    selection_order_pending: bool,
    follow_target: Option<u64>,
    modes: SavedCursorModes,

    power_bar: Option<SavedPowerBar>,
    radar_events: Option<SavedRadarEvents>,

    radar_housing: Option<SavedRadarHousing>,

    credits_counter: Option<i32>,

    lighting: Option<crate::map::lighting::SavedCellLighting>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedCursorModes {
    pub repair: bool,
    pub sell: bool,

    pub planning: bool,
    pub targeting: Option<SavedTargeting>,

    #[serde(default)]
    pub command_bar_closed: bool,

    #[serde(default)]
    pub foundation: Option<((u16, u16), bool)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SavedTargeting {

    BuildingPlacement {
        type_id: String,
        product_id: Option<u64>,
        owner: String,
    },

    SuperWeapon(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SavedLocalViewError {
    #[error("saved selection repeats object {object_id}")]
    DuplicateSelectionReference { object_id: u64 },
    #[error("saved {field} references absent object {object_id}")]
    MissingEntityReference { field: &'static str, object_id: u64 },
    #[error("saved selection order does not match its simulation selection timeline")]
    SelectionTimelineMismatch,
    #[error("saved {field} names unknown {name}")]
    UnknownName { field: &'static str, name: String },
    #[error("saved local view has no Power bar state")]
    MissingPowerBar,
    #[error("saved Power bar has invalid {field}")]
    InvalidPowerState { field: &'static str },
    #[error("saved local lighting has invalid {field}")]
    InvalidLighting { field: &'static str },
}

impl SavedLocalView {
    pub fn new(
        view_bookmarks: [[u16; 2]; 4],
        selection_order: Vec<u64>,
        selection_order_pending: bool,
        follow_target: Option<u64>,
        modes: SavedCursorModes,
    ) -> Result<Self, SavedLocalViewError> {
        let saved = Self {
            view_bookmarks,
            selection_order,
            selection_order_pending,
            follow_target,
            modes,
            power_bar: None,
            radar_events: None,
            radar_housing: None,
            credits_counter: None,
            lighting: None,
        };
        saved.validate_structure()?;
        Ok(saved)
    }

    pub fn validate_structure(&self) -> Result<(), SavedLocalViewError> {
        let mut selected = BTreeSet::new();
        for &object_id in &self.selection_order {
            if !selected.insert(object_id) {
                return Err(SavedLocalViewError::DuplicateSelectionReference { object_id });
            }
        }
        Ok(())
    }

    pub fn view_bookmarks(&self) -> [[u16; 2]; 4] {
        self.view_bookmarks
    }

    pub fn selection_order(&self) -> &[u64] {
        &self.selection_order
    }

    pub fn selection_order_pending(&self) -> bool {
        self.selection_order_pending
    }

    pub fn follow_target(&self) -> Option<u64> {
        self.follow_target
    }

    pub fn modes(&self) -> &SavedCursorModes {
        &self.modes
    }

    pub fn set_power_bar(&mut self, power_bar: SavedPowerBar) {
        self.power_bar = Some(power_bar);
    }

    pub fn take_power_bar(&mut self) -> Option<SavedPowerBar> {
        self.power_bar.take()
    }

    pub fn set_radar_events(&mut self, radar_events: SavedRadarEvents) {
        self.radar_events = Some(radar_events);
    }

    pub fn take_radar_events(&mut self) -> Option<SavedRadarEvents> {
        self.radar_events.take()
    }

    pub fn set_radar_housing(&mut self, housing: Option<SavedRadarHousing>) {
        self.radar_housing = housing;
    }

    pub fn take_radar_housing(&mut self) -> Option<SavedRadarHousing> {
        self.radar_housing.take()
    }

    pub fn set_credits_counter(&mut self, displayed: Option<i32>) {
        self.credits_counter = displayed;
    }

    pub fn take_credits_counter(&mut self) -> Option<i32> {
        self.credits_counter.take()
    }

    pub fn set_lighting(&mut self, lighting: crate::map::lighting::SavedCellLighting) {
        self.lighting = Some(lighting);
    }

    pub fn take_lighting(&mut self) -> Option<crate::map::lighting::SavedCellLighting> {
        self.lighting.take()
    }

    pub fn into_local_input(self) -> (Vec<u64>, bool, Option<u64>) {
        (
            self.selection_order,
            self.selection_order_pending,
            self.follow_target,
        )
    }
}
