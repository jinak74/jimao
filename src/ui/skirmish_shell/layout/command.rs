use super::{
    CHOOSE_MAP_AUTHOR, ChooseMapModalLayout, GAME_TYPE_STATIC, HEADINGS, LAYOUT_SWITCH,
    MAP_LABEL_STATIC, RandomMapSetupLayout, RectPx, SEAT_MENU, SavedSeedLayout, SavedSeedMode,
    SkirmishRowRects, SkirmishShellLayout, TEAM_MENU, TITLE_STATIC, shown_player_rows,
};
use crate::ui::shell::geom::{ScaledRects, ShellScale, right_panel_rects};

pub(crate) const WIDTH: i32 = 1120;
pub(crate) const HEIGHT: i32 = 700;
pub(crate) const HEADER: RectPx = RectPx::new(36, 70, 1048, 1);
pub(crate) const PAGE_TITLE: RectPx = RectPx::new(36, 23, 790, 38);
pub(crate) const BRAND: RectPx = RectPx::new(886, 23, 198, 38);
pub(crate) const MAP_CARD: RectPx = RectPx::new(730, 91, 354, 318);
pub(crate) const PACE_CARD: RectPx = RectPx::new(730, 423, 354, 175);
pub(crate) const MODE_CARD: RectPx = RectPx::new(36, 91, 238, 507);
pub(crate) const MAP_LIST_CARD: RectPx = RectPx::new(292, 91, 391, 507);
pub(crate) const MAP_DETAIL_CARD: RectPx = RectPx::new(701, 91, 383, 507);
pub(crate) const GENERATOR_CARD: RectPx = RectPx::new(36, 91, 579, 507);
pub(crate) const GENERATED_MAP_CARD: RectPx = RectPx::new(634, 91, 450, 507);
pub(crate) const PRESETS_CARD: RectPx = RectPx::new(172, 90, 776, 508);

pub(crate) fn fit(width: u32, height: u32) -> ShellScale {
    ShellScale::fit(WIDTH, HEIGHT, width as i32, height as i32)
}

const ROSTER_TOP: i32 = 154;
const ROW_PITCH: i32 = 25;
const ROSTER_COLUMNS: [(i32, i32); 5] = [(102, 171), (283, 145), (438, 84), (532, 83), (625, 63)];

pub(crate) fn roster_card(visible_rows: usize) -> RectPx {
    RectPx::new(36, 91, 676, (roster_bottom(visible_rows) - 91).max(110))
}

pub(crate) fn rules_card(visible_rows: usize) -> RectPx {
    let y = roster_bottom(visible_rows) + 14;
    RectPx::new(36, y, 676, 106)
}

fn roster_bottom(visible_rows: usize) -> i32 {
    ROSTER_TOP + ROW_PITCH * visible_rows.max(2) as i32 + 8
}

pub(crate) fn skirmish(
    width: u32,
    height: u32,
    available_rows: usize,
    visible_rows: usize,
    can_change_presentation: bool,
    panel_map: bool,
) -> SkirmishShellLayout {
    let shown_rows = shown_player_rows(visible_rows);
    let visible_rows = available_rows.min(shown_rows);
    let rules = rules_card(visible_rows);
    let column = |index: usize, slot| {
        let (x, width) = ROSTER_COLUMNS[index];
        row(x, width, slot)
    };
    let player_name = column(0, 0);
    let map_preview = if panel_map {
        RectPx::new(750, 170, 314, 218)
    } else {
        RectPx::new(750, 184, 314, 182)
    };
    let status_help = RectPx::new(36, 612, 1048, 22);
    let mut positions = vec![
        (TITLE_STATIC, PAGE_TITLE),
        (GAME_TYPE_STATIC, RectPx::new(750, 119, 314, 20)),
        (MAP_LABEL_STATIC, RectPx::new(750, 139, 314, 28)),
        (0x468, map_preview),
        (0x695, status_help),
        (0x6A0, player_name),
        (0x617, RectPx::new(899, 639, 185, 38)),
        (0x7101, RectPx::new(537, 639, 166, 38)),
        (0x5AA, RectPx::new(718, 639, 166, 38)),
        (0x7102, RectPx::new(187, 639, 151, 38)),
        (0x5C0, RectPx::new(36, 639, 136, 38)),
        (TEAM_MENU, RectPx::new(55, rules.y + 30, 310, 24)),
        (SEAT_MENU, RectPx::new(376, rules.y + 30, 315, 24)),
    ];
    if can_change_presentation {
        positions.push((LAYOUT_SWITCH, RectPx::new(353, 639, 169, 38)));
    }
    for (index, id) in [0x54E, 0x693, 0x696, 0x69A, 0x69D].into_iter().enumerate() {
        let col = index % 3;
        let line = index / 3;
        positions.push((
            id,
            RectPx::new(
                55 + col as i32 * 215,
                rules.y + 57 + line as i32 * 23,
                210,
                22,
            ),
        ));
    }
    for (index, id) in [0x529, 0x511, 0x50C].into_iter().enumerate() {
        let y = 475 + index as i32 * 32;
        positions.extend([
            (HEADINGS + 5 + index as u16, RectPx::new(749, y, 132, 26)),
            (id, RectPx::new(887, y, 176, 26)),
        ]);
    }
    for (index, (x, w)) in ROSTER_COLUMNS.into_iter().enumerate() {
        positions.push((HEADINGS + index as u16, RectPx::new(x, 132, w, 20)));
    }

    SkirmishShellLayout {
        scale: ShellScale::unscaled(WIDTH, HEIGHT),
        screen: RectPx::new(0, 0, WIDTH, HEIGHT),
        right_panel: right_panel_rects(WIDTH, HEIGHT),
        statics: positions.into_iter().collect(),
        map_preview,
        player_name,
        rows: SkirmishRowRects {
            ai_type_combos: std::array::from_fn(|index| column(0, index + 1)),
            side_combos: std::array::from_fn(|index| column(1, index)),
            start_combos: std::array::from_fn(|index| column(3, index)),
            team_combos: std::array::from_fn(|index| column(4, index)),
        },
        color_combos: std::array::from_fn(|index| column(2, index)),
        flags: [RectPx::default(); super::SKIRMISH_LONG_ROW_COUNT],
        row_numbers: std::array::from_fn(|index| row(55, 35, index)),
        shown_rows,
        opponent_scrollbar: RectPx::new(
            692,
            ROSTER_TOP,
            18,
            (visible_rows as i32 * ROW_PITCH - 3).max(0),
        ),
        status_help,
        warning_monitor: None,
        wide: can_change_presentation,
    }
    .scaled_rects(fit(width, height))
}

fn row(x: i32, w: i32, index: usize) -> RectPx {
    RectPx::new(x, ROSTER_TOP + ROW_PITCH * index as i32, w, 24)
}

pub(crate) fn choose_map(width: u32, height: u32) -> ChooseMapModalLayout {
    let preview = RectPx::new(720, 161, 345, 282);
    let status_help = RectPx::new(36, 606, 1048, 23);
    let rects = [
        (0x468, preview),
        (0x695, status_help),
        (0x7131, RectPx::new(53, 103, 204, 27)),
        (0x7132, RectPx::new(309, 103, 357, 27)),
        (CHOOSE_MAP_AUTHOR, RectPx::new(720, 518, 345, 31)),
        (0x6C5, RectPx::new(899, 639, 185, 38)),
        (0x5C0, RectPx::new(36, 639, 136, 38)),
        (0x583, RectPx::new(689, 639, 195, 38)),
        (0x7120, RectPx::new(720, 552, 345, 31)),
    ];
    ChooseMapModalLayout {
        scale: ShellScale::unscaled(WIDTH, HEIGHT),
        screen: RectPx::new(0, 0, WIDTH, HEIGHT),
        dialog: RectPx::new(0, 0, WIDTH, HEIGHT),
        mode_list: RectPx::new(53, 137, 204, 446),
        map_list: RectPx::new(309, 178, 357, 405),
        map_search: RectPx::new(309, 137, 357, 32),
        title: PAGE_TITLE,
        preview,
        status_help,
        rects: rects.into_iter().collect(),
    }
    .scaled_rects(fit(width, height))
}

pub(crate) fn random_map(width: u32, height: u32) -> RandomMapSetupLayout {
    let preview = RectPx::new(653, 158, 412, 300);
    let status_help = RectPx::new(36, 606, 1048, 23);
    let readout = RectPx::new(653, 474, 412, 42);
    let rects = [
        (0x468, preview),
        (0x695, status_help),
        (0x7401, RectPx::new(55, 549, 158, 31)),
        (0x7402, RectPx::new(874, 548, 191, 33)),
        (0x7403, RectPx::new(222, 549, 172, 31)),
        (0x7404, RectPx::new(403, 549, 193, 31)),
        (0x621, RectPx::new(419, 639, 155, 38)),
        (0x620, RectPx::new(686, 639, 198, 38)),
        (0x6C5, RectPx::new(899, 639, 185, 38)),
        (0x6C2, RectPx::new(183, 639, 104, 38)),
        (0x6C3, RectPx::new(301, 639, 104, 38)),
        (0x6C4, RectPx::new(588, 639, 84, 38)),
        (0x5C0, RectPx::new(36, 639, 133, 38)),
        (0x6C6, readout),
        (0x7451, readout),
        (
            RandomMapSetupLayout::PROGRESS_BAR,
            RectPx::new(653, 522, 412, 7),
        ),
        (5000, RectPx::new(55, 487, 188, 29)),
    ];
    let label = |index| RectPx::new(55, 157 + index as i32 * 46, 243, 30);
    let control = |index| RectPx::new(309, 158 + index as i32 * 46, 255, 28);
    RandomMapSetupLayout {
        scale: ShellScale::unscaled(WIDTH, HEIGHT),
        screen: RectPx::new(0, 0, WIDTH, HEIGHT),
        dialog: RectPx::new(0, 0, WIDTH, HEIGHT),
        label_rects: std::array::from_fn(label),
        control_rects: std::array::from_fn(control),
        title: PAGE_TITLE,
        preview,
        advanced_label_rects: std::array::from_fn(label),
        advanced_control_rects: std::array::from_fn(control),
        status_help,
        rects: rects.into_iter().collect(),
    }
    .scaled_rects(fit(width, height))
}

pub(crate) fn presets(
    width: u32,
    height: u32,
    mode: SavedSeedMode,
    setup: bool,
) -> SavedSeedLayout {
    let naming = mode == SavedSeedMode::Save;
    SavedSeedLayout {
        scale: ShellScale::unscaled(WIDTH, HEIGHT),
        screen: RectPx::new(0, 0, WIDTH, HEIGHT),
        dialog: PRESETS_CARD,
        title: RectPx::new(193, 109, 734, 39),
        prompt: RectPx::new(193, 155, 734, 29),
        list: RectPx::new(193, 188, 734, if naming { 316 } else { 390 }),
        name_edit: naming.then_some(RectPx::new(193, 521, 734, 38)),
        action: RectPx::new(749, 639, 199, 38),
        convert: None,
        load: setup.then_some(RectPx::new(542, 639, 190, 38)),
        delete: setup.then_some(RectPx::new(335, 639, 190, 38)),
        back: RectPx::new(172, 639, 146, 38),
        blank: RectPx::new(193, 607, 734, 24),
    }
    .scaled_rects(fit(width, height))
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::controller::DialogController;
    use crate::ui::skirmish_shell::{
        ChooseMapContext, ChooseMapModalButton, ChooseMapModalState, choose_map_page,
        game_options::GameOptionsLayout, page::Pointer,
    };

    fn contains(outer: RectPx, inner: RectPx) -> bool {
        inner.w > 0
            && inner.h > 0
            && outer.contains(inner.x, inner.y)
            && outer.contains(inner.x + inner.w - 1, inner.y + inner.h - 1)
    }

    #[test]
    fn command_setup_keeps_largest_visible_roster_clear_of_rules_and_actions() {
        for (width, height) in [(800, 600), (1280, 720), (1800, 720), (1920, 1080)] {
            let layout = skirmish(width, height, 120, 13, true, false);
            let row = layout.rows.side_combos[layout.shown_rows - 1];
            let rules = layout.scale.scale_rect(rules_card(layout.shown_rows));
            assert!(row.y + row.h < rules.y, "{width}x{height}");
            assert!(contains(rules, layout.static_rect(0x69D)));
            assert!(rules.y + rules.h <= layout.status_help.y);
            assert!(contains(layout.screen, layout.map_preview));
            let launch = layout.static_rect(0x617);
            assert!(contains(layout.screen, launch));
            assert!(launch.y >= layout.status_help.y + layout.status_help.h);
            let advanced = GameOptionsLayout::over(&layout);
            assert!(contains(advanced.dialog, advanced.ok));
            assert!(
                advanced
                    .checkboxes()
                    .all(|(_, rect)| contains(advanced.dialog, rect))
            );
        }
    }

    #[test]
    fn command_map_browser_search_and_cancel_are_hit_at_authored_positions() {
        for (width, height) in [(800, 600), (1280, 720), (1800, 720)] {
            let layout = choose_map(width, height);
            let mut controller = DialogController::default();
            let mut chooser =
                ChooseMapModalState::open(ChooseMapContext::Skirmish, 0, None, &[], &[], &layout);
            let root = choose_map_page::sync_page(&mut controller, &chooser, &layout).unwrap();
            let gui = controller.gui();
            let search = gui
                .find_id(root, i32::from(choose_map_page::MAP_SEARCH))
                .unwrap();
            assert!(matches!(
                gui.get(search, jimao_gui::Prop::HitRect).unwrap(),
                Some(jimao_gui::Value::Rect(rect)) if *rect == layout.map_search
            ));
            assert!(!chooser.button_enabled(ChooseMapModalButton::UseMap0x6c5));
            assert!(layout.map_search.y + layout.map_search.h < layout.map_list.y);
            let cancel = layout.rect(0x5C0);
            let point = (cancel.x + cancel.w / 2, cancel.y + cancel.h / 2);
            for step in [Pointer::Move, Pointer::Down, Pointer::Up] {
                let input = choose_map_page::pointer(
                    &mut controller,
                    &mut chooser,
                    &layout,
                    (&[], &[]),
                    &mut None,
                    step,
                    point.0,
                    point.1,
                );
                if matches!(step, Pointer::Up) {
                    assert_eq!(input.activated, Some(ChooseMapModalButton::Cancel0x5c0));
                }
            }
        }
    }
}
