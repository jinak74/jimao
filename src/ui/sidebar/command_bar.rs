use super::Rect;
use crate::rules::ini_parser::IniSection;

pub const COMMAND_NAMES: [&str; 11] = [
    "Team01",
    "Team02",
    "Team03",
    "TypeSelect",
    "Deploy",
    "AttackMove",
    "Guard",
    "Beacon",
    "Stop",
    "PlanningMode",
    "Cheer",
];

pub fn read_button_list(section: &IniSection) -> Vec<Option<usize>> {
    let mut slots: Vec<_> = section
        .read_list("ButtonList", 0x200)
        .unwrap_or_default()
        .into_iter()
        .map(|name| COMMAND_NAMES.iter().position(|known| *known == name))
        .collect();

    for i in 0..slots.len() {
        if slots[i].is_some() && slots[i + 1..].contains(&slots[i]) {
            slots[i] = None;
        }
    }
    slots
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommandBarLayout {
    pub bounds: Rect,
    pub left_cap: Rect,
    pub background: Rect,
    pub right_cap: Rect,
    pub tile_count: usize,
    pub page: usize,
    pub page_count: usize,
}

impl CommandBarLayout {
    pub fn new(
        screen: [u32; 2],
        sidebar_width: u32,
        left: [u32; 2],
        tile: [u32; 2],
        right: [u32; 2],
        open: bool,
    ) -> Option<Self> {
        let width = screen[0].checked_sub(sidebar_width)?;
        let available = width.checked_sub(left[0])?.checked_sub(right[0])?;
        if tile[0] == 0 || tile[1] == 0 || screen[1] < tile[1] {
            return None;
        }
        let count = available / tile[0];
        let right_x = width - right[0];
        let first_x = right_x - count * tile[0];
        let y = screen[1] - tile[1];
        let rect = |x, size: [u32; 2]| Rect {
            x: x as f32,
            y: y as f32,
            w: size[0] as f32,
            h: size[1] as f32,
        };
        Some(Self {
            bounds: rect(0, [width, tile[1]]),
            left_cap: rect(
                if open {
                    first_x - left[0]
                } else {
                    right_x - left[0]
                },
                left,
            ),
            background: rect(first_x, tile),
            right_cap: rect(right_x, right),
            tile_count: if open { count as usize } else { 0 },
            page: 0,
            page_count: 1,
        })
    }

    pub fn moved(self, dx: f32, dy: f32) -> Self {
        let moved = |rect: Rect| Rect {
            x: rect.x + dx,
            y: rect.y + dy,
            ..rect
        };
        Self {
            bounds: moved(self.bounds),
            left_cap: moved(self.left_cap),
            background: moved(self.background),
            right_cap: moved(self.right_cap),
            ..self
        }
    }

    pub fn slot(self, slot: usize) -> Option<Rect> {
        (slot < self.tile_count).then_some(Rect {
            x: self.background.x + slot as f32 * self.background.w,
            ..self.background
        })
    }

    pub fn flush_left(self) -> Self {
        if self.tile_count == 0 {
            return self;
        }
        Self {
            left_cap: Rect {
                x: self.bounds.x,
                ..self.left_cap
            },
            background: Rect {
                x: self.bounds.x + self.left_cap.w,
                ..self.background
            },
            ..self
        }
    }

    pub fn filler(self) -> Option<Rect> {
        let x = self.background.x + self.tile_count as f32 * self.background.w;
        let w = self.right_cap.x - x;
        (self.tile_count > 0 && w > 0.0).then_some(Rect {
            x,
            w,
            ..self.background
        })
    }
}

pub(crate) fn battle_hud_commands(
    frame: super::SidebarFrame,
    compact: bool,
    current_page: usize,
    closed: bool,
    multiplayer: bool,
) -> Option<(CommandBarLayout, Vec<Option<usize>>)> {
    let (width, height) = frame.layout_size();
    let (bar_width, bar_height) = frame.bar_surface_size();
    let thumb = if compact { 50 } else { 39 };
    let tile = if compact { 56 } else { 60 };
    let thumb = thumb.min(bar_width / 2).max(1);
    let tile = tile.min(bar_width.saturating_sub(thumb)).max(1);
    let make = |open| {
        CommandBarLayout::new(
            [width, height],
            width - bar_width,
            [thumb, bar_height],
            [tile, bar_height],
            [0, bar_height],
            open,
        )
        .map(|layout| layout.flush_left().moved(frame.bar_layout_left(), 0.0))
    };
    let open = make(true)?;
    let commands: &[usize] = if multiplayer {
        &[5, 6, 8, 4, 3, 0, 1, 2, 9, 7, 10]
    } else {
        &[5, 6, 8, 4, 3, 0, 1, 2, 9, 10]
    };
    let capacity = open.tile_count.max(1);
    let page_count = commands.len().div_ceil(capacity);
    let page = current_page % page_count;
    if closed {
        return Some((make(false)?, Vec::new()));
    }
    let first = page * capacity;
    let last = (first + capacity).min(commands.len());
    let slots: Vec<_> = commands[first..last].iter().copied().map(Some).collect();
    Some((
        CommandBarLayout {
            tile_count: slots.len().min(open.tile_count),
            page,
            page_count,
            ..open
        },
        slots,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpacerPiece {
    pub source_x: u32,
    pub source_w: u32,
    pub x: u32,
    pub w: u32,
}

pub fn spacer_pieces(cap_x: u32, spacer_w: u32) -> [Option<SpacerPiece>; 2] {
    if cap_x <= spacer_w {
        let whole = SpacerPiece {
            source_x: 0,
            source_w: spacer_w,
            x: 0,
            w: spacer_w,
        };
        return [Some(whole), None];
    }
    let half = spacer_w / 2;
    [
        Some(SpacerPiece {
            source_x: 0,
            source_w: half,
            x: 0,
            w: half,
        }),
        Some(SpacerPiece {
            source_x: half,
            source_w: spacer_w - half,
            x: half,
            w: cap_x - half,
        }),
    ]
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn compact_battle_hud_can_reach_all_commands_with_nonoverlapping_targets() {
        use crate::ui::sidebar::{
            BattleHudSettings, Edge, SidebarChromeLayoutSpec, SidebarFrame, SidebarTheme,
        };
        let spec = SidebarChromeLayoutSpec::battle_hud(
            SidebarTheme::Allied,
            BattleHudSettings {
                compact: true,
                available_height: 360.0,
                panel_width: None,
                minimap_size: None,
                margin: None,
                gap: None,
                columns: 3,
                show_minimap: true,
                show_resources: true,
                dock: Edge::Left,
            },
        );
        let frame = SidebarFrame::for_layout(640, 360, 100, &spec);
        let (first, _) = battle_hud_commands(frame, true, 0, false, true).unwrap();
        assert!(first.page_count > 1);
        let mut reached = Vec::new();
        for page in 0..first.page_count {
            let (layout, slots) = battle_hud_commands(frame, true, page, false, true).unwrap();
            assert_eq!(layout.page, page);
            let mut past = layout.left_cap.x + layout.left_cap.w;
            for (index, command) in slots.into_iter().enumerate() {
                let rect = layout.slot(index).unwrap();
                assert!(rect.x >= past);
                assert!(rect.w >= 44.0 && rect.h >= 44.0);
                assert!(rect.x + rect.w <= layout.bounds.x + layout.bounds.w);
                past = rect.x + rect.w;
                reached.push(command.unwrap());
            }
        }
        reached.sort_unstable();
        assert_eq!(reached, (0..COMMAND_NAMES.len()).collect::<Vec<_>>());
    }

    #[test]
    fn command_identity_keeps_unknown_slots_and_last_duplicate() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[AdvancedCommandBar]\nButtonList=Team01,unknown,,Deploy,team01,Team01\n",
        );
        assert_eq!(
            read_button_list(ini.section_or_empty("AdvancedCommandBar")),
            [None, None, Some(4), None, Some(0)]
        );
    }
    #[test]
    fn original_800_by_600_command_bar_layout() {

        let layout =
            CommandBarLayout::new([800, 600], 168, [28, 32], [52, 32], [28, 32], true).unwrap();
        assert_eq!(layout.tile_count, 11);
        assert_eq!(
            layout.bounds,
            Rect {
                x: 0.,
                y: 568.,
                w: 632.,
                h: 32.
            }
        );
        assert_eq!(layout.left_cap.x, 4.);
        assert_eq!(layout.background.x, 32.);
        assert_eq!(layout.right_cap.x, 604.);
        assert_eq!(
            CommandBarLayout::new([800, 600], 168, [28, 32], [52, 32], [28, 32], false)
                .unwrap()
                .left_cap
                .x,
            576.
        );
    }

    #[test]
    fn flush_left_keeps_bars_that_need_no_move() {
        let bar = |width, open| {
            CommandBarLayout::new([width, 600], 168, [28, 32], [52, 32], [28, 32], open).unwrap()
        };
        assert_eq!(bar(640, true).flush_left(), bar(640, true));
        assert_eq!(bar(640, true).filler(), None);
        assert_eq!(bar(1920, false).flush_left(), bar(1920, false));
        assert_eq!(bar(1920, false).filler(), None);
    }
}
