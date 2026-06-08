use jimao_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Rgba, Value};

use super::layout::{
    RectPx, SEAT_MENU, SKIRMISH_LONG_ROW_COUNT, SKIRMISH_ROW_COUNT,
    SkirmishCheckboxId, SkirmishShellLayout, SkirmishTrackbarId, TEAM_MENU, combo_face_rect,
};
use super::state::{
    OwnerDrawButton, SkirmishComboId, SkirmishComboItem, SkirmishCountryChoice,
    SkirmishHoverTarget as Target, SkirmishShellAction, SkirmishShellState, apply_combo_selection,
    combo_dropdown_max_visible_rows, combo_items, combo_open, combo_rect, player_row_visible,
    selected_combo_item, selected_combo_item_index, status_help_key_for_hover,
};
use crate::map::scenario_menu::MapMenuEntry;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::game_speed::SpeedContext;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::page::{self, PageCue, PageEvent};

pub const DIALOG: DialogResourceId = DialogResourceId(0x0102);

const CONTROLS: [(u16, Target); 19] = [
    (0x54E, Target::Checkbox(SkirmishCheckboxId::ShortGame0x54e)),
    (0x693, Target::Checkbox(SkirmishCheckboxId::McvRepacks0x693)),
    (
        0x696,
        Target::Checkbox(SkirmishCheckboxId::CratesAppear0x696),
    ),
    (
        0x69A,
        Target::Checkbox(SkirmishCheckboxId::SuperWeapons0x69a),
    ),
    (
        0x69D,
        Target::Checkbox(SkirmishCheckboxId::BuildOffAlly0x69d),
    ),
    (0x529, Target::Trackbar(SkirmishTrackbarId::GameSpeed0x529)),
    (0x511, Target::Trackbar(SkirmishTrackbarId::Credits0x511)),
    (0x50C, Target::Trackbar(SkirmishTrackbarId::UnitCount0x50c)),
    (
        0x617,
        Target::OwnerDrawButton(OwnerDrawButton::StartGame0x617),
    ),
    (
        0x7101,
        Target::OwnerDrawButton(OwnerDrawButton::GameOptions),
    ),
    (
        0x5AA,
        Target::OwnerDrawButton(OwnerDrawButton::ChooseMap0x5aa),
    ),
    (0x7102, Target::OwnerDrawButton(OwnerDrawButton::Setups)),
    (
        super::layout::LAYOUT_SWITCH,
        Target::OwnerDrawButton(OwnerDrawButton::SwitchLayout),
    ),
    (0x5C0, Target::OwnerDrawButton(OwnerDrawButton::Back0x5c0)),
    (0x6A0, Target::PlayerName0x6a0),
    (0x468, Target::MapPreview0x468),
    (0x6EC, Target::GameTypeLabel0x6ec),
    (0x5A8, Target::ScenarioLabel0x5a8),
    (0x695, Target::StatusHelp0x695),
];

const PLAYER_NAME: u16 = 0x6A0;

pub const OPPONENT_SCROLL: u16 = 0x7104;

const FLAG: u16 = 0x7300;

const ROW_NUMBER: u16 = 0x7310;

pub const FLAG_ART: u16 = 0x7320;

const NUMBER_TAKEN: Value = Value::Rgba(Rgba(0xFF, 0xFF, 0, 0xFF));
const NUMBER_EMPTY: Value = Value::Rgba(Rgba(0x9F, 0, 0, 0xFF));

const COMBO: u16 = 0x7200;

pub(crate) fn is_start_or_team(id: i32) -> bool {
    let first = i32::from(COMBO);
    (first + 3 * 0x20..first + 5 * 0x20).contains(&id)
        && (id - first) % 0x20 < SKIRMISH_LONG_ROW_COUNT as i32
}

fn control(id: u16) -> Option<Target> {
    CONTROLS
        .iter()
        .find(|(c, _)| *c == id)
        .map(|(_, target)| *target)
}

fn combo_id(state: &SkirmishShellState, kind: u16, slot: usize) -> Option<SkirmishComboId> {
    let row = state.slot_row(slot);
    Some(match kind {
        0 => SkirmishComboId::AiType(row.checked_sub(1).filter(|_| slot > 0)?),
        1 => SkirmishComboId::Side(row),
        2 => SkirmishComboId::Color(row),
        3 => SkirmishComboId::Start(row),
        4 => SkirmishComboId::Team(row),
        _ => return None,
    })
}

const MENUS: [(u16, SkirmishComboId); 2] = [
    (TEAM_MENU, SkirmishComboId::TeamMenu),
    (SEAT_MENU, SkirmishComboId::SeatMenu),
];

const MENU_LIST_W: i32 = 250;

fn menu_of(id: u16) -> Option<SkirmishComboId> {
    MENUS
        .iter()
        .find(|(menu, _)| *menu == id)
        .map(|(_, combo)| *combo)
}

fn any_combo(state: &SkirmishShellState, id: u16) -> Option<SkirmishComboId> {
    menu_of(id).or_else(|| combo_of(state, id).map(|(combo, _)| combo))
}

fn combo_of(state: &SkirmishShellState, id: u16) -> Option<(SkirmishComboId, usize)> {
    let offset = id.checked_sub(COMBO)?;
    let slot = usize::from(offset % 0x20);
    combo_id(state, offset / 0x20, slot)
        .filter(|_| slot < SKIRMISH_LONG_ROW_COUNT)
        .zip(Some(slot))
}

fn flag_slot(id: u16) -> Option<usize> {
    id.checked_sub(FLAG)
        .map(usize::from)
        .filter(|slot| *slot < SKIRMISH_LONG_ROW_COUNT)
}

fn row_number_slot(id: u16) -> Option<usize> {
    id.checked_sub(ROW_NUMBER)
        .map(usize::from)
        .filter(|slot| *slot < SKIRMISH_LONG_ROW_COUNT)
}

use super::layout::HEADINGS;

#[derive(Debug, Clone, Default)]
pub struct SkirmishLabels {
    pub items: Vec<(SkirmishComboItem, String)>,
    pub random_country: String,
    pub menus: [String; 2],
    pub checkboxes: [String; 5],
    pub buttons: [String; 6],
    pub headings: [String; 8],
}

impl SkirmishLabels {
    fn item(&self, item: SkirmishComboItem) -> String {
        let found = self.items.iter().find(|(i, _)| *i == item);
        found.map_or_else(String::new, |(_, label)| label.clone())
    }
}

fn spec() -> NodeSpec {
    let combos = (0..SKIRMISH_LONG_ROW_COUNT).flat_map(|slot| {
        (u16::from(slot == 0)..5).map(move |kind| {
            NodeSpec::new(NodeKind::Combo)
                .id(i32::from(COMBO + kind * 0x20) + slot as i32)
                .with(Prop::OpenAnywhere, Value::Bool(true))
        })
    });
    let flags = (0..SKIRMISH_LONG_ROW_COUNT).map(|slot| (FLAG + slot as u16, Target::FlagPicture));
    let controls = CONTROLS.into_iter().chain(flags).map(|(id, target)| {
        let spec = match target {
            Target::Checkbox(_) => NodeSpec::new(NodeKind::Checkbox),
            Target::Trackbar(_) => {
                NodeSpec::new(NodeKind::Trackbar).with(Prop::RehoverOnRelease, Value::Bool(true))
            }
            Target::OwnerDrawButton(OwnerDrawButton::Back0x5c0) => {
                NodeSpec::new(NodeKind::Button).with(Prop::TabStop, Value::Bool(true))
            }
            Target::OwnerDrawButton(_) => NodeSpec::new(NodeKind::Button),
            Target::PlayerName0x6a0 => NodeSpec::new(NodeKind::Edit)
                .with(
                    Prop::TextInset,
                    Value::Rect(super::layout::FRAMED_EDIT_TEXT_INSET),
                )
                .with(Prop::SelectOnFocus, Value::Bool(true))

                .with(Prop::BlurOnPress, Value::Bool(true))
                .with(
                    Prop::MaxBytes,
                    Value::Int(super::state::PLAYER_NAME_EDIT_LIMIT_BYTES as i32),
                ),

            _ => NodeSpec::new(NodeKind::Text),
        };
        spec.id(id.into())
            .tooltip(status_help_key_for_hover(target).unwrap_or_default())
    });
    let headings = (0..8).map(|index| NodeSpec::new(NodeKind::Text).id((HEADINGS + index).into()));

    let centre = Value::Int((ShellAlign::H_CENTER | ShellAlign::V_CENTER).0.into());
    let row_numbers = (0..SKIRMISH_LONG_ROW_COUNT).map(|slot| {
        NodeSpec::new(NodeKind::Text)
            .id((ROW_NUMBER + slot as u16).into())
            .with(Prop::Align, centre.clone())
    });

    let scroll = NodeSpec::new(NodeKind::List)
        .id(OPPONENT_SCROLL.into())
        .with(Prop::WheelStep, Value::Int(1))
        .with(Prop::RehoverOnRelease, Value::Bool(true))
        .with(Prop::NoSelectionFill, Value::Bool(true));
    let flag_art = (0..SKIRMISH_LONG_ROW_COUNT)
        .map(|slot| NodeSpec::new(NodeKind::Image).id((FLAG_ART + slot as u16).into()));
    let menus = MENUS.map(|(id, combo)| {
        NodeSpec::new(NodeKind::Combo)
            .id(id.into())
            .with(Prop::OpenAnywhere, Value::Bool(true))
            .tooltip(status_help_key_for_hover(Target::ComboFace(combo)).unwrap_or_default())
    });
    NodeSpec::new(NodeKind::Dialog)
        .child(scroll)
        .children(combos)
        .children(menus)
        .children(controls)
        .children(row_numbers)
        .children(headings)
        .children(flag_art)
}

fn flag_art_slot(id: u16) -> Option<usize> {
    id.checked_sub(FLAG_ART)
        .map(usize::from)
        .filter(|slot| *slot < SKIRMISH_LONG_ROW_COUNT)
}

pub fn show_flags<'a>(gui: &mut Gui, root: NodeId, flag: impl Fn(usize) -> Option<&'a str>) {
    let Ok(children) = gui.tree().children(root) else {
        return;
    };
    let Some(first) = children.len().checked_sub(SKIRMISH_LONG_ROW_COUNT) else {
        return;
    };
    let nodes: [Option<NodeId>; SKIRMISH_LONG_ROW_COUNT] =
        std::array::from_fn(|slot| children.get(first + slot).copied());
    for (slot, node) in nodes.into_iter().enumerate() {
        let Some(node) = node.filter(|node| {
            gui.id_of(*node) == Some(i32::from(FLAG_ART) + slot as i32)
        }) else {
            continue;
        };
        let art = flag(slot).unwrap_or_default();
        if !matches!(gui.get(node, Prop::Art), Ok(Some(Value::Text(old))) if old == art) {
            let _ = gui.set(node, Prop::Art, Value::Text(art.to_owned()));
        }
    }
}

fn rect(
    state: &SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: u16,
) -> Option<RectPx> {
    let slot_shows = |slot: usize| {
        slot < layout.shown_rows && player_row_visible(state, maps, state.slot_row(slot))
    };
    if let Some((combo, slot)) = combo_of(state, id) {
        return combo_rect(layout, state, combo).filter(|_| slot_shows(slot));
    }
    if let Some(combo) = menu_of(id) {
        return combo_rect(layout, state, combo);
    }
    if let Some(slot) = flag_slot(id).or_else(|| flag_art_slot(id)) {
        return layout.flags.get(slot).copied().filter(|_| slot_shows(slot));
    }
    if let Some(slot) = row_number_slot(id) {
        return layout
            .row_numbers
            .get(slot)
            .copied()
            .filter(|_| slot_shows(slot));
    }
    if id == OPPONENT_SCROLL {
        return super::state::opponent_scroll_geometry(layout, state, maps).map(|g| g.outer);
    }

    layout.statics.get(id)
}

pub fn sync_page(
    controller: &mut DialogController,
    state: &SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
) -> Option<NodeId> {

    if controller.root_in(DIALOG).is_none() {
        controller.ensure_active(DIALOG);
    }
    controller.set_scale(layout.scale);
    let root = controller.root_in(DIALOG)?;
    let gui = controller.gui_mut();
    page::ensure_built(gui, root, spec);
    page::sync_rects(gui, root, |id| rect(state, layout, maps, id));
    let scrollbar_w = jimao_gui::shell::list::ListMetrics::scaled(layout.scale).scrollbar_w;

    let flip = match layout.shown_rows > SKIRMISH_ROW_COUNT {
        true => layout.status_help.y,
        false => i32::MAX,
    };
    for (slot, kind) in (0..SKIRMISH_LONG_ROW_COUNT).flat_map(|slot| (0..5).map(move |k| (slot, k)))
    {
        let Some(id) = combo_id(state, kind, slot) else {
            continue;
        };
        let items = combo_items(state, maps, id);
        let face = match selected_combo_item(state, id) {
            Some(SkirmishComboItem::Country(SkirmishCountryChoice::Random)) => {
                labels.random_country.clone()
            }
            Some(item) => labels.item(item),
            None => String::new(),
        };
        let swatches = items.iter().map(|item| match item {
            SkirmishComboItem::Color(color) => color.to_string(),
            _ => String::new(),
        });
        let selected = selected_combo_item_index(state, maps, id).map_or(-1, |row| row as i32);
        let node = COMBO + kind * 0x20 + slot as u16;

        let hit = combo_rect(layout, state, id).map(|rect| combo_face_rect(rect, layout.scale));
        for (prop, value) in [
            (Prop::HitRect, Value::Rect(hit.unwrap_or_default())),
            (
                Prop::Items,
                Value::Items(items.iter().map(|item| labels.item(*item)).collect()),
            ),
            (Prop::Swatches, Value::Items(swatches.collect())),
            (Prop::Selected, Value::Int(selected)),
            (Prop::Text, Value::Text(face)),
            (Prop::Enabled, Value::Bool(combo_open(state, id))),
            (
                Prop::VisibleRows,
                Value::Int(combo_dropdown_max_visible_rows(id)),
            ),

            (
                Prop::PopupWiden,
                Value::Int(if matches!(kind, 3 | 4) {
                    scrollbar_w
                } else {
                    0
                }),
            ),
            (Prop::PopupFlipBelow, Value::Int(flip)),
        ] {
            page::set(gui, root, node, prop, value);
        }
    }

    for ((node, combo), caption) in MENUS.into_iter().zip(&labels.menus) {
        let items = combo_items(state, maps, combo);
        let face = combo_rect(layout, state, combo).map(|rect| combo_face_rect(rect, layout.scale));
        let popup = face.map(|face| {
            let mut popup = jimao_gui::shell::combobox::ComboPopup::new(
                face,
                layout.scale,
                items.len(),
                0,
                0,
            );
            popup.rect.w = layout
                .scale
                .derive_rect(RectPx::new(0, 0, MENU_LIST_W, 0), |rect| rect)
                .w
                .max(face.w);
            if popup.rect.y + popup.rect.h > layout.status_help.y {
                popup.rect.y = face.y - 1 - popup.rect.h;
            }
            popup.rect
        });
        for (prop, value) in [
            (Prop::HitRect, Value::Rect(face.unwrap_or_default())),

            (Prop::RowCount, Value::Int(items.len() as i32)),
            (Prop::Selected, Value::Int(-1)),
            (Prop::Text, Value::Text(caption.clone())),
            (Prop::Enabled, Value::Bool(combo_open(state, combo))),
            (Prop::PopupRect, Value::Rect(popup.unwrap_or_default())),
        ] {
            page::set(gui, root, node, prop, value);
        }
    }
    let (rows, shown) = super::state::opponent_scroll_rows(state, maps).unwrap_or_default();
    for (prop, value) in [
        (Prop::RowCount, rows),
        (Prop::VisibleRows, shown),
        (Prop::Top, state.first_opponent),
    ] {
        page::set(gui, root, OPPONENT_SCROLL, prop, Value::Int(value as i32));
    }
    let name = Value::Text(state.player_name.clone());
    page::set(gui, root, PLAYER_NAME, Prop::Text, name);
    for (index, heading) in (HEADINGS..).zip(&labels.headings) {
        page::set(gui, root, index, Prop::Text, Value::Text(heading.clone()));
    }

    for slot in 0..SKIRMISH_LONG_ROW_COUNT {
        let row = state.slot_row(slot);
        let taken = row == 0
            || state
                .opponents
                .get(row - 1)
                .is_some_and(super::state::SkirmishShellOpponent::is_active);
        let node = ROW_NUMBER + slot as u16;
        page::set(
            gui,
            root,
            node,
            Prop::Text,
            Value::Text((row + 1).to_string()),
        );
        page::set(
            gui,
            root,
            node,
            Prop::Color,
            if taken {
                NUMBER_TAKEN.clone()
            } else {
                NUMBER_EMPTY.clone()
            },
        );
    }
    let mut captions = labels.checkboxes.iter().chain(&labels.buttons);
    for (id, target) in CONTROLS {
        if matches!(target, Target::OwnerDrawButton(_)) {
            let caption = captions.next().cloned().unwrap_or_default();
            page::set(gui, root, id, Prop::Text, Value::Text(caption));
        }
        match target {
            Target::Checkbox(checkbox) => {
                let caption = captions.next().cloned().unwrap_or_default();
                page::set(gui, root, id, Prop::Text, Value::Text(caption));
                let checked = match checkbox {
                    SkirmishCheckboxId::ShortGame0x54e => state.short_game,
                    SkirmishCheckboxId::McvRepacks0x693 => state.mcv_redeploy,
                    SkirmishCheckboxId::CratesAppear0x696 => state.crates,
                    SkirmishCheckboxId::SuperWeapons0x69a => state.super_weapons,
                    SkirmishCheckboxId::BuildOffAlly0x69d => state.build_off_ally,
                };
                page::set(gui, root, id, Prop::Checked, Value::Bool(checked));
            }
            Target::Trackbar(trackbar) => {
                let range = state.trackbar_bounds.visual_range(trackbar);
                for (prop, value) in [
                    (Prop::Min, range.min),
                    (Prop::Max, range.max),
                    (Prop::Step, range.step),
                    (Prop::Pos, trackbar_value(state, trackbar).0),
                ] {
                    page::set(gui, root, id, prop, Value::Int(value));
                }
                let shown = trackbar_value(state, trackbar).1;
                page::set(gui, root, id, Prop::Text, Value::Text(shown));
            }
            _ => {}
        }
    }
    Some(root)
}

fn checkbox_value(state: &mut SkirmishShellState, id: SkirmishCheckboxId) -> &mut bool {
    match id {
        SkirmishCheckboxId::ShortGame0x54e => &mut state.short_game,
        SkirmishCheckboxId::McvRepacks0x693 => &mut state.mcv_redeploy,
        SkirmishCheckboxId::CratesAppear0x696 => &mut state.crates,
        SkirmishCheckboxId::SuperWeapons0x69a => &mut state.super_weapons,
        SkirmishCheckboxId::BuildOffAlly0x69d => &mut state.build_off_ally,
    }
}

fn trackbar_value(state: &SkirmishShellState, id: SkirmishTrackbarId) -> (i32, String) {
    let bounds = state.trackbar_bounds;
    match id {
        SkirmishTrackbarId::GameSpeed0x529 => (
            SpeedContext::Offline.visual_position(state.game_speed),
            SpeedContext::Offline.value_text(state.game_speed),
        ),
        SkirmishTrackbarId::Credits0x511 => (
            bounds.credits_visual_position(state.starting_credits),
            state.credits().to_string(),
        ),
        SkirmishTrackbarId::UnitCount0x50c => (state.unit_count, state.unit_count.to_string()),
    }
}

fn set_trackbar_value(state: &mut SkirmishShellState, id: SkirmishTrackbarId, visual: i32) -> bool {
    let (value, stored) = match id {
        SkirmishTrackbarId::GameSpeed0x529 => (
            SpeedContext::Offline.stored_speed(visual),
            &mut state.game_speed,
        ),
        SkirmishTrackbarId::Credits0x511 => (
            state.trackbar_bounds.credits_from_visual_position(visual),
            &mut state.starting_credits,
        ),
        SkirmishTrackbarId::UnitCount0x50c => (visual, &mut state.unit_count),
    };
    std::mem::replace(stored, value) != value
}

fn handle(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    events: Vec<PageEvent>,
) -> (Vec<PageCue>, Option<SkirmishShellAction>) {
    let (mut cues, mut action) = (Vec::new(), None);
    for event in events {
        match event {
            PageEvent::Cue(cue) => cues.push(cue),
            PageEvent::TextChanged(PLAYER_NAME, name) => {
                state.player_name = crate::util::native_string::acp_round_trip(&name);
            }
            PageEvent::Activated(id) => {
                if let Some(Target::OwnerDrawButton(button)) = control(id) {
                    action = Some(match button {
                        OwnerDrawButton::StartGame0x617 => SkirmishShellAction::StartGame,
                        OwnerDrawButton::ChooseMap0x5aa => SkirmishShellAction::ChooseMap,
                        OwnerDrawButton::GameOptions => SkirmishShellAction::GameOptions,
                        OwnerDrawButton::Setups => SkirmishShellAction::Setups,
                        OwnerDrawButton::SwitchLayout => SkirmishShellAction::SwitchLayout,
                        OwnerDrawButton::Back0x5c0 => SkirmishShellAction::BackOrExit,
                    });
                }
            }
            PageEvent::Toggled(id, on) => {
                match control(id) {

                    Some(Target::Checkbox(SkirmishCheckboxId::ShortGame0x54e))
                        if state.short_game != on =>
                    {
                        crate::skirmish_launch::click_short_game(
                            &mut state.short_game,
                            &mut state.session.bases,
                        );
                    }
                    Some(Target::Checkbox(checkbox)) => *checkbox_value(state, checkbox) = on,
                    _ => {}
                }
            }
            PageEvent::Picked(id, row) => {
                let combo = any_combo(state, id);
                let item = combo.and_then(|combo| {
                    combo_items(state, maps, combo)
                        .get(usize::try_from(row).ok()?)
                        .copied()
                });
                if let (Some(combo), Some(item)) = (combo, item) {
                    apply_combo_selection(state, combo, item);
                }
            }

            PageEvent::Slid {
                id,
                value,
                final_: false,
            } => {
                if let Some(Target::Trackbar(trackbar)) = control(id)
                    && set_trackbar_value(state, trackbar, value)
                {
                    cues.push(PageCue::ListClick);
                }
            }
            _ => {}
        }
    }
    (cues, action)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    Down,
    Move,
    Up,
}

pub fn slider_held(gui: &Gui) -> bool {
    gui.pressed()
        .is_some_and(|node| gui.tree().kind(node) == Ok(NodeKind::Trackbar))
}

pub fn pointer_held(gui: &Gui) -> bool {
    slider_held(gui)
        || gui
            .pressed()
            .is_some_and(|node| gui.tree().kind(node) == Ok(NodeKind::List))
}

fn take_scroll(
    controller: &DialogController,
    state: &mut SkirmishShellState,
    events: &[PageEvent],
) {
    if events.contains(&PageEvent::Scrolled(OPPONENT_SCROLL))
        && let Some(root) = controller.root_in(DIALOG)
        && let Some(top) = page::int(controller.gui(), root, OPPONENT_SCROLL, Prop::Top)
    {
        state.first_opponent = top.max(0) as usize;
    }
}

pub fn route(controller: &mut DialogController, at: Pointer, x: i32, y: i32) -> Vec<PageEvent> {
    match at {
        Pointer::Down => controller.on_pointer_down(x, y),
        Pointer::Move => controller.on_pointer_move(x, y),
        Pointer::Up => controller.on_pointer_up(x, y),
    }
    let raw = controller.drain_events();
    page::page_events(controller.gui(), raw)
}

#[allow(clippy::too_many_arguments)]
pub fn pointer(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
    at: Pointer,
    x: i32,
    y: i32,
) -> (Vec<PageCue>, Option<SkirmishShellAction>) {
    if sync_page(controller, state, layout, maps, labels).is_none() {
        return (Vec::new(), None);
    }
    let open_menu = open_menu_top(controller);
    let mut events = route(controller, at, x, y);
    keep_menu_open(controller, state, maps, open_menu, &mut events);
    take_scroll(controller, state, &events);
    handle(state, maps, events)
}

pub fn menu_rows(
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
    id: u16,
) -> Option<Vec<(String, bool)>> {
    let items = combo_items(state, maps, menu_of(id)?);
    Some(
        items
            .into_iter()
            .map(|item| (labels.item(item), item.pickable()))
            .collect(),
    )
}

fn open_menu_top(controller: &DialogController) -> Option<(u16, usize)> {
    let gui = controller.gui();
    let node = gui.popup()?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    menu_of(id)?;
    Some((id, gui.combo_drop_down(node)?.popup.first))
}

fn keep_menu_open(
    controller: &mut DialogController,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    open: Option<(u16, usize)>,
    events: &mut Vec<PageEvent>,
) {
    let Some((menu, top)) = open else {
        return;
    };
    let Some(at) = events.iter().position(|event| match *event {
        PageEvent::Picked(id, row) if id == menu => menu_of(id)
            .and_then(|combo| {
                combo_items(state, maps, combo)
                    .get(usize::try_from(row).ok()?)
                    .copied()
            })
            .is_some_and(|item| !item.pickable()),
        _ => false,
    }) else {
        return;
    };
    events.remove(at);
    events.retain(|event| *event != PageEvent::Cue(PageCue::ComboClose));
    if let Some(node) = controller.control(DIALOG, menu) {
        let _ = controller.gui_mut().open_popup(node, top);
    }
}

pub fn poll(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
) -> (bool, Option<crate::util::time::Instant>) {
    let gui = controller.gui();
    let held = controller.top_id() == Some(DIALOG)
        && gui
            .pressed()
            .is_some_and(|node| gui.id_of(node) == Some(OPPONENT_SCROLL.into()));
    if !held {
        return (false, None);
    }
    let next = controller.poll();
    let raw = controller.drain_events();
    let events = page::page_events(controller.gui(), raw);
    take_scroll(controller, state, &events);
    (!events.is_empty(), next)
}

pub fn wheel(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
    lines: f32,
) -> bool {
    if sync_page(controller, state, layout, maps, labels).is_none() {
        return false;
    }
    let gui = controller.gui();
    if gui.popup().is_some() || pointer_held(gui) {
        return false;
    }
    let Some(node) = controller.control(DIALOG, OPPONENT_SCROLL) else {
        return false;
    };
    let now = controller.now();
    let scrolled = controller.gui_mut().wheel_list(node, lines as i32, now);
    let events = controller.gui_mut().drain_events();
    let events = page::page_events(controller.gui(), events);
    take_scroll(controller, state, &events);
    scrolled
}

pub fn key(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    event: Option<jimao_gui::InputEvent>,
    measure: impl Fn(&str) -> u32,
) -> bool {
    if controller.focused_control(DIALOG) != Some(PLAYER_NAME) {
        return false;
    }
    let Some(event) = event else {
        return true;
    };
    controller.on_input(event);
    let raw = controller.drain_events();
    handle(state, &[], page::page_events(controller.gui(), raw));
    scroll_player_name(controller, measure);
    true
}

pub fn over_name(controller: &DialogController, x: i32, y: i32) -> bool {
    let gui = controller.gui();
    let node = controller
        .root_in(DIALOG)
        .and_then(|root| gui.hit_at(root, x, y, true));
    node.is_some() && node == controller.control(DIALOG, PLAYER_NAME)
}

pub fn scroll_player_name(controller: &mut DialogController, measure: impl Fn(&str) -> u32) {
    if let Some(node) = controller.control(DIALOG, PLAYER_NAME) {
        let _ = controller.gui_mut().keep_caret_in_view(node, &measure);
    }
}

pub fn hover_target(
    gui: &Gui,
    root: Option<NodeId>,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    x: i32,
    y: i32,
) -> Option<Target> {
    if state.choose_map_modal.is_some() || state.validation_modal.is_some() {
        return None;
    }
    if state.game_options.is_some() {
        return super::game_options::hovered(gui).map(Target::GameOptions);
    }
    if let Some(open) = open_combo(gui, state)
        && let Some(list) = gui.popup().and_then(|node| gui.combo_drop_down(node))
        && let Some(row) = list.popup.row_at(x, y)
    {
        let item = combo_items(state, maps, open.id).get(row).copied();
        return item.map(|item| Target::ComboItem { id: open.id, item });
    }
    let node = gui
        .hovered()
        .filter(|node| root.is_some() && gui.tree().parent(*node) == Ok(root))?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    match (any_combo(state, id), flag_slot(id)) {
        (Some(combo), _) => Some(Target::ComboFace(combo)),
        (_, Some(_)) => Some(Target::FlagPicture),
        _ => control(id),
    }
}

pub fn open_combo(
    gui: &Gui,
    state: &SkirmishShellState,
) -> Option<super::state::OpenComboDropdown> {
    let node = gui.popup()?;
    let id = any_combo(state, u16::try_from(gui.id_of(node)?).ok()?)?;
    let list = gui.combo_drop_down(node)?;
    let (top_index, hot_row) = (list.popup.first, list.hot_row);
    Some(super::state::OpenComboDropdown {
        id,
        top_index,
        hot_row,
    })
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::controller::DialogController;

    fn number_prop(
        slot: usize,
        first_opponent: usize,
        rows: usize,
        edit: impl FnOnce(&mut SkirmishShellState),
        prop: Prop,
    ) -> Option<Value> {
        let mut state = SkirmishShellState::default();
        state.first_opponent = first_opponent;
        edit(&mut state);
        let layout = crate::ui::skirmish_shell::layout::compute_layout_for_rows(800, 600, rows);
        let mut controller = DialogController::default();
        let root = sync_page(
            &mut controller,
            &state,
            &layout,
            &[],
            &SkirmishLabels::default(),
        )?;
        page::get(controller.gui(), root, ROW_NUMBER + slot as u16, prop).cloned()
    }

    fn number_text(slot: usize, first_opponent: usize, rows: usize) -> Option<String> {
        match number_prop(slot, first_opponent, rows, |_| {}, Prop::Text)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn only_the_start_and_team_combos_centre_on_the_wide_page() {
        let state = SkirmishShellState::default();
        for (slot, kind) in (0..SKIRMISH_LONG_ROW_COUNT).flat_map(|s| (0..5).map(move |k| (s, k))) {
            let id = i32::from(COMBO + kind * 0x20) + slot as i32;
            let start_or_team = matches!(
                combo_id(&state, kind, slot),
                Some(SkirmishComboId::Start(_) | SkirmishComboId::Team(_))
            );
            assert_eq!(is_start_or_team(id), start_or_team, "kind {kind} slot {slot}");
        }
        for id in [TEAM_MENU, SEAT_MENU, PLAYER_NAME, ROW_NUMBER, OPPONENT_SCROLL] {
            assert!(!is_start_or_team(i32::from(id)), "{id:#x}");
        }
    }

    #[test]
    fn row_numbers_start_at_one_on_the_players_row() {
        assert_eq!(number_text(0, 0, 8).as_deref(), Some("1"));
        assert_eq!(number_text(1, 0, 8).as_deref(), Some("2"));
        assert_eq!(number_text(7, 0, 8).as_deref(), Some("8"));
    }

    #[test]
    fn row_numbers_follow_scrolled_player_positions() {

        assert_eq!(number_text(1, 8, 13).as_deref(), Some("10"));
        assert_eq!(number_text(12, 8, 13).as_deref(), Some("21"));
    }

    #[test]
    fn row_numbers_take_the_empty_seat_color() {

        assert_eq!(
            number_prop(0, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_TAKEN.clone())
        );
        assert_eq!(
            number_prop(1, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_TAKEN.clone())
        );
        assert_eq!(
            number_prop(2, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_EMPTY.clone())
        );
        assert_eq!(
            number_prop(7, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_EMPTY.clone())
        );
    }

    #[test]
    fn filling_an_empty_seat_turns_its_number_yellow() {
        let fill_second = |state: &mut SkirmishShellState| {
            state.opponents[1].row_type = crate::ui::skirmish_shell::state::SkirmishAiRowType::Hard;
        };
        assert_eq!(
            number_prop(2, 0, 8, fill_second, Prop::Color),
            Some(NUMBER_TAKEN.clone())
        );
    }

    #[test]
    fn row_numbers_sit_left_of_the_name_box() {
        let layout = crate::ui::skirmish_shell::layout::compute_layout(800, 600);
        assert!(
            layout
                .row_numbers
                .iter()
                .all(|number| number.x + number.w <= layout.player_name.x)
        );
    }
}
