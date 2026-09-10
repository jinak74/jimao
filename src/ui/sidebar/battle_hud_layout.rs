use super::{Edge, PanelPlaces, SidebarChromeLayoutSpec, SidebarPart, SidebarTheme};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BattleHudLayout {
    pub compact: bool,
    pub margin: f32,
    pub gap: f32,
    pub resource_height: f32,
    pub resources_expanded: bool,
    pub status_y: f32,
    pub status_height: f32,
    pub button_size: [f32; 2],
    pub scroll_size: [f32; 2],
    pub command_height: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BattleHudSettings {
    pub(crate) compact: bool,
    pub(crate) available_height: f32,
    pub(crate) panel_width: Option<u16>,
    pub(crate) minimap_size: Option<u16>,
    pub(crate) margin: Option<u16>,
    pub(crate) gap: Option<u16>,
    pub(crate) columns: usize,
    pub(crate) show_minimap: bool,
    pub(crate) show_resources: bool,
    pub(crate) dock: Edge,
}

impl SidebarChromeLayoutSpec {
    pub(crate) fn battle_hud(theme: SidebarTheme, settings: BattleHudSettings) -> Self {
        use SidebarPart::*;

        let compact = settings.compact;
        let touch_target = if compact { 44.0 } else { 30.0 };
        let margin = settings.margin.map_or(7.0, f32::from).clamp(3.0, 40.0);
        let gap = settings.gap.map_or(4.0, f32::from).clamp(2.0, 24.0);
        let minimum_width = touch_target * 4.0 + margin * 2.0 + gap * 3.0;
        let width = settings
            .panel_width
            .map_or(if compact { 204.0 } else { 220.0 }, f32::from)
            .clamp(minimum_width, 480.0);
        let inner = width - 2.0 * margin;
        let button_width = ((inner - 3.0 * gap) / 4.0).floor();
        let button_pitch = button_width + gap;
        let columns = settings.columns.clamp(2, 5);
        // Widen the tiles before adding columns that would be too small to tap.
        let columns = if compact {
            columns.min(((inner + gap) / (44.0 + gap)).floor() as usize)
        } else {
            columns
        };
        let cell_width = ((inner - gap * (columns - 1) as f32) / columns as f32).floor();
        let cell_height = (cell_width * 0.72).round().clamp(touch_target, 76.0);
        let row_height = cell_height + gap;
        let footer = touch_target + gap + margin;
        let resource_height = if settings.show_resources {
            if compact { 29.0 } else { 32.0 }
        } else {
            19.0
        };
        let radar_y = margin + resource_height + gap;
        let status_height = if compact { 26.0 } else { 23.0 };
        let room_for_radar = settings.available_height
            - radar_y
            - status_height
            - (touch_target + gap) * 2.0
            - row_height
            - footer
            - 2.0 * gap;
        let radar_size = if settings.show_minimap && room_for_radar >= 40.0 {
            settings
                .minimap_size
                .map_or(if compact { 108.0 } else { 146.0 }, f32::from)
                .clamp(40.0, inner.min(room_for_radar))
                .floor()
        } else {
            0.0
        };
        let status_y = radar_y + radar_size + if radar_size > 0.0 { gap } else { 0.0 };
        let utility_y = status_y + status_height + gap;
        let grid_y = utility_y + (touch_target + gap) * 2.0;
        let scroll_width = ((inner - gap) / 2.0).floor();
        let mut spec = Self {
            theme,
            side_text: [232, 247, 242],
            label_text: [223, 241, 234],
            parts: SidebarPart::STOCK_ORDER.map(|part| match part {
                Radar | Minimap if radar_size == 0.0 => None,
                _ => Some(part),
            }),
            places: PanelPlaces {
                side: settings.dock,
                ..PanelPlaces::ORIGINAL
            },
            sidebar_width: width,
            side_height: width,
            side2_height: row_height,
            side3_height: footer,
            radar_width: radar_size,
            radar_height: radar_size,
            cameo_columns: columns as f32,
            cameo_column_pitch: cell_width + gap,
            cameo_cell_source_width: 63.0,
            cameo_width: cell_width,
            cameo_height: cell_height,
            cameo_row_height: row_height,
            strip_footer: footer,
            power_bar_tile_height: 1.0,
            battle_hud: Some(BattleHudLayout {
                compact,
                margin,
                gap,
                resource_height,
                resources_expanded: settings.show_resources,
                status_y,
                status_height,
                button_size: [button_width, touch_target],
                scroll_size: [scroll_width, touch_target],
                command_height: if compact { 48 } else { 38 },
            }),
            ..Self::default()
        };
        for (part, x, y) in [
            (Credits, margin, margin),
            (Money, 0.0, 0.0),
            (Top, margin, utility_y),
            (Diplomacy, 0.0, 0.0),
            (Options, button_pitch, 0.0),
            (Radar, ((width - radar_size) / 2.0).floor(), radar_y),
            (Minimap, 0.0, 0.0),
            (Middle, margin, utility_y),
            (Repair, button_pitch * 2.0, 0.0),
            (Sell, button_pitch * 3.0, 0.0),
            (Tabs, 0.0, touch_target + gap),
            (Buildings, 0.0, 0.0),
            (Defenses, button_pitch, 0.0),
            (Infantry, button_pitch * 2.0, 0.0),
            (Vehicles, button_pitch * 3.0, 0.0),
            (Cameos, margin, grid_y),
            (ScrollUp, 0.0, gap),
            (ScrollDown, scroll_width + gap, gap),
            (Power, margin, margin),
        ] {
            spec.part_places[part as usize] = [x, y];
        }
        spec
    }

    pub(crate) fn battle_hud_button_sizes(&self) -> Option<[Option<[f32; 2]>; 7]> {
        let hud = self.battle_hud?;
        let control = Some(hud.button_size);
        let scroll = Some(hud.scroll_size);
        Some([control, control, control, scroll, scroll, control, control])
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::sidebar::{SidebarFrame, compute_layout_with_spec};

    #[test]
    fn dock_and_tactical_surfaces_leave_every_control_inside_its_panel() {
        for (compact, width, height) in [(true, 640, 350), (false, 1280, 720)] {
            for dock in [Edge::Left, Edge::Right] {
                let spec = SidebarChromeLayoutSpec::battle_hud(
                    SidebarTheme::Allied,
                    BattleHudSettings {
                        compact,
                        available_height: height as f32,
                        panel_width: None,
                        minimap_size: None,
                        margin: None,
                        gap: None,
                        columns: 3,
                        show_minimap: true,
                        show_resources: true,
                        dock,
                    },
                );
                let frame = SidebarFrame::for_layout(width, height, 100, &spec);
                let layout = compute_layout_with_spec(spec, frame);
                let hud = spec.battle_hud.unwrap();
                let world = frame.tactical_rect();
                let panel = frame.column();
                assert_eq!(world.2 + panel.2, width);
                assert_eq!(world.3 + frame.strip().3, height);
                assert!(layout.side2_tile_count > 0);
                for part in [
                    SidebarPart::Diplomacy,
                    SidebarPart::Options,
                    SidebarPart::Repair,
                    SidebarPart::Sell,
                    SidebarPart::Buildings,
                    SidebarPart::Defenses,
                    SidebarPart::Infantry,
                    SidebarPart::Vehicles,
                ] {
                    let [x, y] = layout.origin(&spec, part);
                    assert!(x >= layout.sidebar_x);
                    assert!(x + hud.button_size[0] <= layout.sidebar_x + spec.sidebar_width);
                    assert!(y + hud.button_size[1] <= layout.cameo_grid_top);
                    if compact {
                        assert!(hud.button_size.into_iter().all(|dimension| dimension >= 44.0));
                    }
                }
                assert!(layout.minimap_rect(&spec).h >= 40.0);
                assert!(
                    layout.origin(&spec, SidebarPart::ScrollDown)[1] + hud.scroll_size[1]
                        <= height as f32
                );
            }
        }
    }
}
