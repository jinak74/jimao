use jimao_gui::shell::list::list_box_rect;
use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

use super::{
    BACK_BUTTON, CAMPAIGN_DIALOG, CAMPAIGN_LIST, CampaignMenu, CampaignShellState, EMBLEMS,
    LOAD_BUTTON, SAVED_GAME_BUTTON, emblem_slot,
};
use crate::assets::client_install::ClientCampaign;
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::{menu_page, page};

pub(crate) const DIFFICULTIES: [u16; 3] = [0x791, 0x792, 0x793];
pub(crate) const DIFFICULTY_LABELS: [&str; 3] = [
    "JIM:CampaignDifficultyEasy",
    "JIM:CampaignDifficultyNormal",
    "JIM:CampaignDifficultyHard",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Emblem(usize),
    Listed(usize),
    AresListed(usize),
}

impl Selection {
    pub(crate) fn can_start(self, rows: Option<&[ClientCampaign]>) -> bool {
        match self {
            Self::Listed(index) => rows
                .and_then(|rows| rows.get(index))
                .is_some_and(|row| row.enabled),
            Self::Emblem(_) | Self::AresListed(_) => true,
        }
    }

    pub(crate) fn can_set_difficulty(self, rows: Option<&[ClientCampaign]>) -> bool {
        match self {
            Self::Listed(index) => rows
                .and_then(|rows| rows.get(index))
                .is_some_and(|row| row.enabled && !row.no_difficulty),
            Self::Emblem(_) | Self::AresListed(_) => true,
        }
    }
}

pub(crate) fn selected(
    controller: &DialogController,
    campaign: &CampaignShellState,
    rows: Option<&[ClientCampaign]>,
) -> Option<Selection> {
    if rows.is_some() {
        return family_list_selected(controller, CAMPAIGN_DIALOG).map(Selection::Listed);
    }
    if let Some(list) = campaign.menu().list() {
        return family_list_selected(controller, CAMPAIGN_DIALOG)
            .and_then(|row| list.campaign(row))
            .map(Selection::AresListed);
    }
    campaign.selected_side().map(Selection::Emblem)
}

#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub window: RectPx,
    pub masthead: RectPx,
    pub rail: RectPx,
    pub rail_title: RectPx,
    pub listing: RectPx,
    pub briefing: RectPx,
    pub hero: RectPx,
    pub briefing_label: RectPx,
    pub title: RectPx,
    pub synopsis: RectPx,
    pub difficulty_label: RectPx,
    pub difficulty: [RectPx; 3],
    pub back: RectPx,
    pub saves: RectPx,
    pub start: RectPx,
    pub row_height: i32,
    density: f32,
}

impl Layout {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let (w, h) = (width as i32, height as i32);
        let window = RectPx::new(0, 0, w, h);
        let wide = w * 10 >= h * 11;
        let reference_width = if wide { 1120.0 } else { 930.0 };
        let density = (w as f32 / reference_width)
            .min(h as f32 / 690.0)
            .clamp(0.28, 1.8);
        let px = |n: f32| (n * density).round() as i32;
        let margin = px(40.0);
        let gap = px(18.0);
        let top = px(130.0);
        let footer = h - margin - px(48.0);
        let body = RectPx::new(margin, top, w - 2 * margin, footer - gap - top);
        let (rail, briefing) = if wide {
            let left = 35 * body.w / 100;
            (
                RectPx::new(body.x, body.y, left, body.h),
                RectPx::new(body.x + left + gap, body.y, body.w - left - gap, body.h),
            )
        } else {
            let upper = 39 * (body.h - gap) / 100;
            (
                RectPx::new(body.x, body.y, body.w, upper),
                RectPx::new(body.x, body.y + upper + gap, body.w, body.h - upper - gap),
            )
        };
        let pad = px(18.0);
        let rail_title = RectPx::new(rail.x + pad, rail.y + pad, rail.w - 2 * pad, px(25.0));
        let listing = RectPx::new(
            rail_title.x,
            rail_title.y + rail_title.h + gap,
            rail_title.w,
            rail.h - 2 * pad - rail_title.h - gap,
        );
        let hero = RectPx::new(briefing.x, briefing.y, briefing.w, 42 * briefing.h / 100);
        let line_x = briefing.x + pad;
        let line_w = briefing.w - 2 * pad;
        let briefing_label = RectPx::new(line_x, hero.y + pad, line_w, px(25.0));
        let title = RectPx::new(line_x, hero.y + hero.h - pad - px(48.0), line_w, px(48.0));
        let difficulty_y = briefing.y + briefing.h - pad - px(40.0);
        let difficulty_label = RectPx::new(line_x, difficulty_y - px(30.0), line_w, px(22.0));
        let synopsis_y = hero.y + hero.h + pad;
        let cell_width = (line_w - px(16.0)) / 3;
        Self {
            window,
            masthead: RectPx::new(margin, margin, body.w, top - margin - gap),
            rail,
            rail_title,
            listing,
            briefing,
            hero,
            briefing_label,
            title,
            synopsis: RectPx::new(
                line_x,
                synopsis_y,
                line_w,
                (difficulty_label.y - synopsis_y).max(0),
            ),
            difficulty_label,
            difficulty: std::array::from_fn(|i| {
                RectPx::new(
                    line_x + i as i32 * (cell_width + px(8.0)),
                    difficulty_y,
                    cell_width,
                    px(40.0),
                )
            }),
            back: RectPx::new(margin, footer, px(126.0), px(48.0)),
            saves: RectPx::new(margin + px(136.0), footer, px(242.0), px(48.0)),
            start: RectPx::new(w - margin - px(210.0), footer, px(210.0), px(48.0)),
            row_height: px(43.0),
            density,
        }
    }

    pub(crate) fn px(self, value: f32) -> i32 {
        (self.density * value).round() as i32
    }

    pub(crate) fn track(self, menu: &CampaignMenu, slot: usize) -> Option<RectPx> {
        menu.campaign(slot)?;
        let count = (0..EMBLEMS.len())
            .filter(|&other| menu.campaign(other).is_some())
            .count() as i32;
        let row = (0..slot)
            .filter(|&other| menu.campaign(other).is_some())
            .count() as i32;
        let gap = self.px(8.0);
        let height = self
            .px(84.0)
            .min((self.listing.h - (count - 1) * gap) / count);
        Some(RectPx::new(
            self.listing.x,
            self.listing.y + row * (height + gap),
            self.listing.w,
            height,
        ))
    }

    pub(crate) fn control(self, menu: &CampaignMenu, listed: bool, id: u16) -> Option<RectPx> {
        match id {
            BACK_BUTTON => Some(self.back),
            SAVED_GAME_BUTTON => Some(self.saves),
            LOAD_BUTTON => Some(self.start),
            CAMPAIGN_LIST if listed => Some(list_box_rect(self.listing)),
            _ => DIFFICULTIES
                .iter()
                .position(|&step| step == id)
                .map(|i| self.difficulty[i])
                .or_else(|| {
                    (!listed)
                        .then(|| self.track(menu, emblem_slot(id)?))
                        .flatten()
                }),
        }
    }
}

pub(crate) fn sync(
    controller: &mut DialogController,
    layout: Layout,
    campaign: &CampaignShellState,
    rows: Option<&[ClientCampaign]>,
) {
    controller.set_scale_in(CAMPAIGN_DIALOG, RETAIL_SCALE);
    let menu = campaign.menu();
    let row_count = rows
        .map(<[_]>::len)
        .or_else(|| menu.list().map(|list| list.campaigns().len()));
    let initial = rows.map_or(Some(0), |rows| rows.iter().position(|row| row.enabled));
    let initial = initial.filter(|&row| row_count.is_some_and(|count| row < count));
    let new_list = row_count.is_some() && find_family_list(controller, CAMPAIGN_DIALOG).is_none();
    let button = |id, key: &str| {
        NodeSpec::new(NodeKind::Button)
            .id(i32::from(id))
            .label(key)
            .with(Prop::TabStop, Value::Bool(true))
    };
    let nodes = || {
        let mut root = NodeSpec::new(NodeKind::Dialog);
        if let Some(count) = row_count {
            root = root.child(
                NodeSpec::new(NodeKind::List)
                    .id(CAMPAIGN_LIST.into())
                    .with(Prop::TabStop, Value::Bool(true))
                    .with(Prop::RowCount, Value::Int(count as i32))
                    .with(
                        Prop::Selected,
                        Value::Int(initial.map_or(-1, |row| row as i32)),
                    )
                    .with(Prop::WheelStep, Value::Int(1)),
            );
        } else {
            for (slot, id) in EMBLEMS.into_iter().enumerate() {
                if let Some(track) = menu.campaign(slot) {
                    let key = if track.caption.is_empty() {
                        track.battle
                    } else {
                        track.caption
                    };
                    root = root.child(button(id, super::headquarters_text_key(key)));
                }
            }
        }
        for (id, key) in DIFFICULTIES.into_iter().zip(DIFFICULTY_LABELS) {
            root = root.child(button(id, key));
        }
        root.child(button(LOAD_BUTTON, "JIM:CampaignStartOperation"))
            .child(button(SAVED_GAME_BUTTON, "JIM:CampaignLoadSavedGame"))
            .child(button(BACK_BUTTON, "JIM:HqBack"))
    };
    menu_page::sync_nodes(
        controller,
        CAMPAIGN_DIALOG,
        nodes,
        |id| layout.control(menu, row_count.is_some(), id),
        &[],
    );
    let selection = selected(controller, campaign, rows);
    let Some(root) = controller.root_in(CAMPAIGN_DIALOG) else {
        return;
    };
    let list = find_family_list(controller, CAMPAIGN_DIALOG);
    let gui = controller.gui_mut();
    if let Some(list) = list {
        let _ = gui.set(list, Prop::RowHeight, Value::Int(layout.row_height));
        if new_list && let Some(initial) = initial {
            let _ = gui.ensure_row_visible(list, initial);
        }
    }
    let start = selection.is_some_and(|choice| choice.can_start(rows));
    page::set(gui, root, LOAD_BUTTON, Prop::Enabled, Value::Bool(start));
    let difficulty = selection.is_some_and(|choice| choice.can_set_difficulty(rows));
    for id in DIFFICULTIES {
        page::set(gui, root, id, Prop::Enabled, Value::Bool(difficulty));
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn campaign_controls_fit_standard_phone_and_desktop_surfaces() {
        for (w, h) in [
            (640, 480),
            (800, 600),
            (1280, 720),
            (1480, 720),
            (720, 1480),
        ] {
            let layout = Layout::new(w, h);
            let menu = CampaignMenu::Stock;
            for rect in
                layout
                    .difficulty
                    .into_iter()
                    .chain([layout.back, layout.saves, layout.start])
            {
                assert!(rect.x >= 0 && rect.y >= 0 && rect.w > 0 && rect.h > 0);
                assert!(rect.x + rect.w <= w as i32 && rect.y + rect.h <= h as i32);
            }
            assert!(layout.saves.x + layout.saves.w <= layout.start.x);
            let first = layout.track(&menu, 0).expect("Allied campaign");
            let second = layout.track(&menu, 1).expect("Soviet campaign");
            assert!(first.y + first.h <= second.y);
            assert!(layout.synopsis.h > 0);
        }
    }

    #[test]
    fn campaign_switches_selection_before_requesting_launch() {
        let mut campaign = CampaignShellState::open(1, CampaignMenu::Stock);
        assert_eq!(campaign.selected_side(), Some(0));
        assert!(campaign.select_side(1));
        assert_eq!(campaign.selected_side(), Some(1));
        assert!(!campaign.select_side(99));
        assert_eq!(campaign.selected_side(), Some(1));
    }

    #[test]
    fn tracks_difficulty_and_launch_use_separate_hit_targets() {
        use jimao_gui::{InputEvent, MouseButton};

        let mut controller = DialogController::default();
        controller.reset_to(CAMPAIGN_DIALOG);
        let campaign = CampaignShellState::open(1, CampaignMenu::Stock);
        let layout = Layout::new(1024, 768);
        sync(&mut controller, layout, &campaign, None);
        for (rect, expected) in [
            (layout.track(campaign.menu(), 1).unwrap(), EMBLEMS[1]),
            (layout.difficulty[2], DIFFICULTIES[2]),
            (layout.start, LOAD_BUTTON),
        ] {
            let x = rect.x + rect.w / 2;
            let y = rect.y + rect.h / 2;
            let button = MouseButton::Left;
            controller.on_input(InputEvent::PointerDown { x, y, button });
            controller.on_input(InputEvent::PointerUp { x, y, button });
            let events = controller.drain_events();
            let activations: Vec<_> = page::page_events(controller.gui(), events)
                .into_iter()
                .filter_map(|event| match event {
                    page::PageEvent::Activated(id) => Some(id),
                    _ => None,
                })
                .collect();
            assert_eq!(activations, [expected]);
        }
    }

    #[test]
    fn campaign_catalog_applies_per_operation_difficulty_and_launch_rules() {
        let row = ClientCampaign {
            id: "first".into(),
            chapter: "chapter".into(),
            group: "group".into(),
            description: "First operation".into(),
            scenario: "opening.map".into(),
            loose_scenario: false,
            cd: -1,
            final_movie: String::new(),
            enabled: true,
            no_difficulty: false,
            build_off_ally: false,
        };
        let rows = [
            ClientCampaign {
                enabled: false,
                ..row.clone()
            },
            ClientCampaign {
                no_difficulty: true,
                ..row.clone()
            },
            row,
        ];
        let mut controller = DialogController::default();
        controller.reset_to(CAMPAIGN_DIALOG);
        let campaign = CampaignShellState::open(1, CampaignMenu::Stock);
        let layout = Layout::new(1024, 768);
        let enabled = |controller: &DialogController, id| {
            let root = controller.root_in(CAMPAIGN_DIALOG).unwrap();
            page::get(controller.gui(), root, id, Prop::Enabled) == Some(&Value::Bool(true))
        };
        sync(&mut controller, layout, &campaign, Some(&rows));
        assert_eq!(
            selected(&controller, &campaign, Some(&rows)),
            Some(Selection::Listed(1))
        );
        assert!(enabled(&controller, LOAD_BUTTON));
        assert!(!enabled(&controller, DIFFICULTIES[0]));
        super::super::catalog::navigate(&mut controller, jimao_gui::Key::Down);
        sync(&mut controller, layout, &campaign, Some(&rows));
        assert!(enabled(&controller, DIFFICULTIES[0]));
        super::super::catalog::navigate(&mut controller, jimao_gui::Key::Home);
        sync(&mut controller, layout, &campaign, Some(&rows));
        assert!(!enabled(&controller, LOAD_BUTTON));
    }
}
