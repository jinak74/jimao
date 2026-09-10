pub(crate) mod cameo_order;
#[cfg(all(test, any(tests_ui, tests_app_presentation)))]
mod cameo_order_tests;
pub mod command_bar;
mod frame;
pub mod gadget_flash;
mod layout_spec;
pub mod power_bar_anim;
mod sidebar_view;

use crate::sim::production::ProductionCategory;

pub use frame::{BOTTOM_STRIP_HEIGHT_PX, Edge, PanelPlaces, SidebarFrame};
mod battle_hud_layout;
pub(crate) use battle_hud_layout::BattleHudSettings;
pub use battle_hud_layout::BattleHudLayout;
pub use layout_spec::{ArtKey, PartKind, SidebarChromeLayoutSpec, SidebarPart, SidebarTheme};
pub use power_bar_anim::PowerBarAnimState;
pub(crate) use sidebar_view::ArmedSidebarEntry;
#[cfg(test)]
pub(crate) use sidebar_view::build_sidebar_view;
pub(crate) use sidebar_view::append_added_grids;
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) use sidebar_view::strip_items;
pub(crate) use sidebar_view::apply_observer_strip;
pub(crate) use sidebar_view::build_sidebar_view_with_spec;
pub(crate) use sidebar_view::{CameoFactoryStatus, ObjectCameoDrawInputs, draw_object_cameo};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn shown(self, shown: bool) -> Self {
        if shown {
            self
        } else {
            Self {
                w: 0.0,
                h: 0.0,
                ..self
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Building,
    Defense,
    Infantry,
    Vehicle,
}

impl SidebarTab {

    pub(crate) fn for_category(category: ProductionCategory) -> Self {
        match category {
            ProductionCategory::Building => Self::Building,
            ProductionCategory::Defense => Self::Defense,
            ProductionCategory::Infantry => Self::Infantry,
            ProductionCategory::Vehicle
            | ProductionCategory::Aircraft
            | ProductionCategory::Ship => Self::Vehicle,
        }
    }

    pub fn all() -> [Self; 4] {
        [Self::Building, Self::Defense, Self::Infantry, Self::Vehicle]
    }

    pub fn category(self) -> ProductionCategory {
        match self {
            Self::Building => ProductionCategory::Building,
            Self::Defense => ProductionCategory::Defense,
            Self::Infantry => ProductionCategory::Infantry,
            Self::Vehicle => ProductionCategory::Vehicle,
        }
    }

    pub fn default_active_tab() -> Self {
        default_active_tab()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Building => "Build",
            Self::Defense => "Def",
            Self::Infantry => "Inf",
            Self::Vehicle => "Veh",
        }
    }

    pub fn tab_index(self) -> usize {
        match self {
            Self::Building => 0,
            Self::Defense => 1,
            Self::Infantry => 2,
            Self::Vehicle => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarAction {
    None,
    OpenPauseMenu,
    OpenDiplomacy,
    SelectTab(SidebarTab),

    CameoPress {
        type_id: String,
        right: bool,
        shift: bool,
        at_build_limit: bool,
    },

    SuperWeaponPress {
        section: String,
        right: bool,
    },

    ToggleRepairMode,

    ToggleSellMode,
    Deploy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SidebarItem {
    pub rect: Rect,
    pub type_id: String,
    pub display_name: String,
    pub cost: Option<i32>,
    pub has_cameo_art: bool,

    pub alt_cameo: bool,

    pub flash_darkened: bool,
    pub queue_category: ProductionCategory,

    pub enabled: bool,
    pub at_build_limit: bool,
    pub progress: f32,
    pub queued_count: usize,

    pub is_building_this_type: bool,

    pub is_held_this_type: bool,
    pub is_ready: bool,

    pub is_on_hold: bool,
    pub is_armed: bool,

    pub is_superweapon: bool,

    pub super_weapon_section: Option<String>,

    pub super_weapon_display: Option<crate::sim::superweapon::SuperWeaponDisplay>,
}

impl SidebarItem {

    pub fn cameo_rect(&self) -> Rect {
        self.rect
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SidebarTabButton {
    pub tab: SidebarTab,
    pub rect: Rect,

    pub active: bool,

    pub disabled: bool,

    pub frame_index: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SidebarToggleButton {
    pub rect: Rect,
    pub action: SidebarAction,

    pub active: bool,

    pub frame_index: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SidebarScrollButton {
    pub rect: Rect,

    pub disabled: bool,

    pub frame_index: u8,
}

impl SidebarLayout {

    pub fn origin(&self, spec: &SidebarChromeLayoutSpec, part: SidebarPart) -> [f32; 2] {
        let [x, y] = spec.place(part);
        match part.panel() {
            None => [self.sidebar_x + x, y],
            Some(SidebarPart::Cameos) => [
                self.sidebar_x + spec.place(SidebarPart::Cameos)[0] + x,
                self.cameo_grid_bottom + y,
            ],
            Some(panel) => {
                let [panel_x, panel_y] = self.origin(spec, panel);
                [panel_x + x, panel_y + y]
            }
        }
    }

    pub fn minimap_rect(&self, spec: &SidebarChromeLayoutSpec) -> Rect {
        let [x, y] = self.origin(spec, SidebarPart::Minimap);
        Rect {
            x,
            y,
            w: spec.radar_width,
            h: spec.radar_height,
        }
        .shown(spec.shows(SidebarPart::Radar))
    }

    pub fn cameo_grid_height(&self) -> f32 {
        self.cameo_grid_bottom - self.cameo_grid_top
    }

    pub fn grid_origin(&self, spec: &SidebarChromeLayoutSpec) -> [f32; 2] {
        [
            self.origin(spec, SidebarPart::Cameos)[0] + spec.cameo_inset_x,
            self.cameo_grid_top + spec.cameo_inset_y,
        ]
    }
}

impl SidebarView {

    pub fn button(&self, part: SidebarPart) -> Option<(Rect, u8)> {
        let scroll = |button: &SidebarScrollButton| (button.rect, button.frame_index);
        let toggle = |button: &SidebarToggleButton| (button.rect, button.frame_index);
        match part {
            SidebarPart::Diplomacy => Some(scroll(&self.top_buttons[0])),
            SidebarPart::Options => Some(scroll(&self.top_buttons[1])),
            SidebarPart::Repair => Some(toggle(&self.repair_button)),
            SidebarPart::Sell => Some(toggle(&self.sell_button)),
            SidebarPart::ScrollDown => Some(scroll(&self.scroll_down_button)),
            SidebarPart::ScrollUp => Some(scroll(&self.scroll_up_button)),
            _ => {
                let index = SidebarPart::TABS.iter().position(|&tab| tab == part)?;
                self.tabs
                    .iter()
                    .find(|button| button.tab.tab_index() == index)
                    .map(|button| (button.rect, button.frame_index))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarLayout {
    pub sidebar_x: f32,

    pub cameo_grid_top: f32,
    pub cameo_grid_bottom: f32,
    pub side3_y: f32,

    pub side2_tile_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AddedGrid {
    pub part: usize,
    pub tab: SidebarTab,
    pub origin: [f32; 2],
    pub columns: usize,
    pub rows: usize,
    pub scroll_rows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AddedGridView {
    pub part: usize,
    pub first: usize,
    pub len: usize,

    pub rect: Rect,

    pub scroll_rows: usize,
    pub max_scroll_rows: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObserverEntry {

    pub origin: [f32; 2],

    pub side: i32,

    pub country: i32,
    pub name: String,
    pub rgb: [u8; 3],

    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SidebarView {
    pub panel_rect: Rect,
    pub layout: SidebarLayout,

    pub credits: i32,

    pub observer: Option<Vec<ObserverEntry>>,
    pub power_produced: i32,
    pub power_drained: i32,
    pub low_power: bool,
    pub scroll_rows: usize,
    pub max_scroll_rows: usize,
    pub tabs: Vec<SidebarTabButton>,

    pub items: Vec<SidebarItem>,

    pub flash_empty_slots: Vec<Rect>,
    pub added_grids: Vec<AddedGridView>,

    pub repair_button: SidebarToggleButton,

    pub sell_button: SidebarToggleButton,

    pub top_buttons: [SidebarScrollButton; 2],
    pub scroll_down_button: SidebarScrollButton,
    pub scroll_up_button: SidebarScrollButton,
}

pub fn default_active_tab() -> SidebarTab {
    SidebarTab::Building
}

pub(crate) fn compute_layout_with_spec(
    spec: SidebarChromeLayoutSpec,
    frame: SidebarFrame,
) -> SidebarLayout {
    let (_, screen_h) = frame.layout_screen();

    let row_height = (spec.cameo_row_height as i32).max(1);
    let strip_y = spec.place(SidebarPart::Cameos)[1];
    let rows = ((screen_h as i32 - strip_y as i32 - spec.strip_footer as i32) / row_height).max(0)
        as usize;
    SidebarLayout {
        sidebar_x: frame.layout_left(),
        cameo_grid_top: strip_y,
        cameo_grid_bottom: strip_y + (rows as i32 * row_height) as f32,

        side3_y: strip_y
            + rows as f32
                * if spec.cameo_columns > 2.0 {
                    row_height as f32
                } else {
                    spec.side2_height
                },
        side2_tile_count: rows,
    }
}

pub fn power_bar_rect(layout: &SidebarLayout, spec: SidebarChromeLayoutSpec) -> Rect {
    let [x, y] = layout.origin(&spec, SidebarPart::Power);
    Rect {
        x,
        y,
        w: 8.0,
        h: layout.cameo_grid_height(),
    }
    .shown(spec.shows(SidebarPart::Power))
}

pub(crate) fn hit_test_item(item: &SidebarItem, right_click: bool, shift: bool) -> SidebarAction {
    if !item.is_superweapon {
        return SidebarAction::CameoPress {
            type_id: item.type_id.clone(),
            right: right_click,
            shift,
            at_build_limit: item.at_build_limit,
        };
    }

    SidebarAction::SuperWeaponPress {
        section: item
            .super_weapon_section
            .clone()
            .unwrap_or_else(|| item.display_name.clone()),
        right: right_click,
    }
}

#[cfg(all(test, tests_ui))]
mod native_geometry_tests;
