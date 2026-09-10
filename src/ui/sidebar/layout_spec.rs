#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTheme {
    #[default]
    Allied,
    Soviet,
    Yuri,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarPart {

    Credits,

    Money,

    Top,

    Diplomacy,
    Options,

    Radar,

    Minimap,

    Middle,

    Repair,
    Sell,
    Tabs,

    Buildings,
    Defenses,
    Infantry,
    Vehicles,

    Cameos,

    ScrollDown,
    ScrollUp,
    Power,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtKey {
    Art,
    RowArt,
    EmptyRowArt,
    EndArt,
    FootArt,
}

impl ArtKey {
    pub const ALL: [Self; 5] = [
        Self::Art,
        Self::RowArt,
        Self::EmptyRowArt,
        Self::EndArt,
        Self::FootArt,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Art => "Art",
            Self::RowArt => "RowArt",
            Self::EmptyRowArt => "EmptyRowArt",
            Self::EndArt => "EndArt",
            Self::FootArt => "FootArt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {

    Image,

    Text,

    Button,

    Tab,

    Radar,

    Minimap,

    Panel,

    CameoGrid,
    PowerBar,
}

impl SidebarPart {

    pub const STOCK_ORDER: [Self; 19] = [
        Self::Credits,
        Self::Money,
        Self::Top,
        Self::Diplomacy,
        Self::Options,
        Self::Radar,
        Self::Minimap,
        Self::Middle,
        Self::Repair,
        Self::Sell,
        Self::Tabs,
        Self::Buildings,
        Self::Defenses,
        Self::Infantry,
        Self::Vehicles,
        Self::Cameos,
        Self::ScrollDown,
        Self::ScrollUp,
        Self::Power,
    ];

    pub const TABS: [Self; 4] = [Self::Buildings, Self::Defenses, Self::Infantry, Self::Vehicles];

    pub const fn panel(self) -> Option<Self> {
        match self {
            Self::Money => Some(Self::Credits),
            Self::Diplomacy | Self::Options => Some(Self::Top),
            Self::Minimap => Some(Self::Radar),
            Self::Repair | Self::Sell | Self::Tabs => Some(Self::Middle),
            Self::Buildings | Self::Defenses | Self::Infantry | Self::Vehicles => Some(Self::Tabs),
            Self::ScrollDown | Self::ScrollUp => Some(Self::Cameos),
            Self::Credits | Self::Top | Self::Radar | Self::Middle | Self::Cameos | Self::Power => {
                None
            }
        }
    }

    pub const fn kind(self) -> PartKind {
        match self {
            Self::Credits | Self::Top | Self::Middle => PartKind::Image,
            Self::Money => PartKind::Text,
            Self::Diplomacy
            | Self::Options
            | Self::Repair
            | Self::Sell
            | Self::ScrollDown
            | Self::ScrollUp => PartKind::Button,
            Self::Buildings | Self::Defenses | Self::Infantry | Self::Vehicles => PartKind::Tab,
            Self::Radar => PartKind::Radar,
            Self::Minimap => PartKind::Minimap,
            Self::Tabs => PartKind::Panel,
            Self::Cameos => PartKind::CameoGrid,
            Self::Power => PartKind::PowerBar,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Credits => "Credits",
            Self::Money => "Money",
            Self::Top => "Top",
            Self::Diplomacy => "Diplomacy",
            Self::Options => "Options",
            Self::Radar => "Radar",
            Self::Minimap => "Minimap",
            Self::Middle => "Middle",
            Self::Repair => "Repair",
            Self::Sell => "Sell",
            Self::Tabs => "Tabs",
            Self::Buildings => "Buildings",
            Self::Defenses => "Defenses",
            Self::Infantry => "Infantry",
            Self::Vehicles => "Vehicles",
            Self::Cameos => "Cameos",
            Self::ScrollDown => "ScrollDown",
            Self::ScrollUp => "ScrollUp",
            Self::Power => "Power",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SidebarChromeLayoutSpec {
    pub theme: SidebarTheme,

    pub side_text: [u8; 3],

    pub label_text: [u8; 3],

    pub parts: [Option<SidebarPart>; 19],

    pub places: super::PanelPlaces,

    pub sidebar_width: f32,

    pub side_height: f32,

    pub field: crate::ui::field_layout::FieldLayout,

    pub side2_height: f32,
    pub side3_height: f32,

    pub part_places: [[f32; 2]; 19],

    pub radar_width: f32,
    pub radar_height: f32,

    pub cameo_inset_x: f32,
    pub cameo_inset_y: f32,

    pub cameo_columns: f32,

    pub cameo_column_pitch: f32,

    pub cameo_cell_source_width: f32,
    pub cameo_width: f32,
    pub cameo_height: f32,

    pub cameo_row_height: f32,

    pub strip_footer: f32,
    pub power_bar_tile_height: f32,
    pub battle_hud: Option<super::BattleHudLayout>,
}

impl SidebarChromeLayoutSpec {
    pub fn stock() -> Self {
        Self::for_theme(SidebarTheme::Allied)
    }

    pub fn for_theme(theme: SidebarTheme) -> Self {
        Self::for_theme_and_positions(theme, matches!(theme, SidebarTheme::Allied))
    }

    pub fn for_theme_and_positions(theme: SidebarTheme, gdi_positions: bool) -> Self {
        let mut spec = Self {
            theme,
            side2_height: 50.0,
            side3_height: 26.0,
            ..Self::default()
        };
        crate::ui::match_layout::MatchLayout::original(gdi_positions).apply_to_sidebar(&mut spec);

        spec.cameo_cell_source_width = spec.cameo_column_pitch;
        spec
    }
}

impl SidebarChromeLayoutSpec {

    pub fn place(&self, part: SidebarPart) -> [f32; 2] {
        self.part_places[part as usize]
    }

    pub fn radar_movie_origin(&self) -> [f32; 2] {
        let [x, y] = self.place(SidebarPart::Minimap);
        [x - 3.0, y - 1.0]
    }

    pub fn grid_size(&self, columns: usize, rows: usize) -> [f32; 2] {
        [
            columns as f32 * self.cameo_column_pitch,
            rows as f32 * self.cameo_row_height,
        ]
    }

    pub fn columns(&self) -> usize {
        (self.cameo_columns as usize).max(1)
    }

    pub fn apply_player_columns(&mut self, columns: usize) {
        let columns = columns.clamp(2, 5);
        if columns == 2 {
            return;
        }
        let span = 2.0 * self.cameo_column_pitch;
        let gap = (self.cameo_column_pitch - self.cameo_width).max(0.0);
        let pitch = span / columns as f32;
        let width = (pitch - gap).max(1.0);
        let scale = width / self.cameo_width.max(1.0);
        self.cameo_columns = columns as f32;
        self.cameo_column_pitch = pitch;
        self.cameo_width = width;
        self.cameo_height = (self.cameo_height * scale).max(1.0);
        self.cameo_row_height = (self.cameo_row_height * scale).max(1.0);
    }

    pub fn shows(&self, part: SidebarPart) -> bool {
        self.parts.contains(&Some(part))
    }

    pub fn parts_in_order(&self) -> impl Iterator<Item = SidebarPart> + '_ {
        self.parts.iter().flatten().copied()
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn gdi_positions_are_independent_of_the_art_theme() {
        use SidebarPart::{Defenses, Minimap, Power, Tabs};
        let allied = SidebarChromeLayoutSpec::for_theme(SidebarTheme::Allied);
        let soviet = SidebarChromeLayoutSpec::for_theme(SidebarTheme::Soviet);
        assert_eq!(allied.place(Tabs), [26.0, 39.0]);
        assert_eq!(soviet.place(Tabs), [20.0, 39.0]);

        let soviet_gdi =
            SidebarChromeLayoutSpec::for_theme_and_positions(SidebarTheme::Soviet, true);
        assert_eq!(soviet_gdi.theme, SidebarTheme::Soviet);
        assert_eq!(soviet_gdi.place(Tabs), [26.0, 39.0]);
        assert_eq!(soviet_gdi.place(Defenses), [29.0, 0.0]);
        assert_eq!(soviet_gdi.cameo_column_pitch, 63.0);
        assert_eq!(soviet_gdi.place(Power), [5.0, 227.0]);
        assert_eq!(soviet_gdi.place(Minimap), [16.0, 1.0]);

        let allied_nod =
            SidebarChromeLayoutSpec::for_theme_and_positions(SidebarTheme::Allied, false);
        assert_eq!(allied_nod.theme, SidebarTheme::Allied);
        assert_eq!(allied_nod.place(Tabs), [20.0, 39.0]);
        assert_eq!(allied_nod.place(Defenses), [32.0, 0.0]);
        assert_eq!(allied_nod.cameo_column_pitch, 64.0);
        assert_eq!(allied_nod.place(Power), [0.0, 227.0]);

        assert_eq!(allied_nod.place(Minimap), [16.0, 1.0]);

        assert_eq!(allied_nod.radar_movie_origin(), [13.0, 0.0]);
    }

    #[test]
    fn player_columns_share_the_original_span_without_overlapping() {
        let stock = SidebarChromeLayoutSpec::stock();
        let span = 2.0 * stock.cameo_column_pitch;
        for columns in 3..=5 {
            let mut spec = stock;
            spec.apply_player_columns(columns);
            assert_eq!(spec.columns(), columns);

            assert_eq!(spec.sidebar_width, stock.sidebar_width);

            let right = spec.cameo_inset_x + columns as f32 * spec.cameo_column_pitch;
            assert!((right - (stock.cameo_inset_x + span)).abs() < 0.01);

            assert!(spec.cameo_width < spec.cameo_column_pitch);
            assert!(spec.cameo_height < spec.cameo_row_height);

            assert_eq!(spec.cameo_cell_source_width, stock.cameo_cell_source_width);

            let ratio = spec.cameo_height / spec.cameo_width;
            assert!((ratio - 48.0 / 60.0).abs() < 0.001);
        }
    }

    #[test]
    fn two_columns_leave_the_original_numbers_alone() {
        let stock = SidebarChromeLayoutSpec::stock();
        let mut spec = stock;
        spec.apply_player_columns(2);
        assert_eq!(spec, stock);
    }
}
