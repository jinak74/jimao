use jimao_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::ui::shell::geom::{ShellAlign, ShellScale};

use super::layout::{ChooseMapModalButton, ChooseMapModalLayout, RectPx};
use super::page::Pointer;
use super::state::{
    ChooseMapHoverTarget, ChooseMapModalState, status_help_key_for_choose_map_hover,
};
use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
use crate::skirmish_modes::SkirmishGameMode;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::page::{self, PageCue, PageEvent};
use jimao_gui::shell::list::ListScrollPart;

pub const DIALOG: DialogResourceId = DialogResourceId(0x006B);

const MODE_LIST: u16 = 0x6EB;
pub const MAP_LIST: u16 = 0x553;
const PREVIEW: u16 = 0x468;
const STATUS_HELP: u16 = 0x695;

const HEADINGS: [(u16, &str, &str); 3] = [
    (0x7130, "GUI:SelectEngagement", "Select Engagement"),
    (0x7131, "GUI:GameType", "Game Type"),
    (0x7132, "GUI:GameMap", "Game Map"),
];

pub const MAP_SEARCH: u16 = 0x7121;

pub const MAP_SEARCH_INSET: RectPx = RectPx::new(2, 0, 2, 0);

const AUTHOR: u16 = super::CHOOSE_MAP_AUTHOR;
const BUTTONS: [(u16, ChooseMapModalButton); 4] = [
    (0x6C5, ChooseMapModalButton::UseMap0x6c5),
    (0x5C0, ChooseMapModalButton::Cancel0x5c0),
    (0x583, ChooseMapModalButton::CreateRandomMap0x583),

    (0x7120, ChooseMapModalButton::Favorite),
];

fn button_of(id: u16) -> Option<ChooseMapModalButton> {
    BUTTONS
        .iter()
        .find(|(b, _)| *b == id)
        .map(|(_, button)| *button)
}

fn surface(window: RectPx) -> RectPx {
    RectPx::new(window.x, window.y, window.w + 1, window.h + 1)
}

fn spec() -> NodeSpec {

    let list = |id: u16| {
        NodeSpec::new(NodeKind::List)
            .id(id.into())
            .with(Prop::Align, Value::Int(0))
    };
    let help = |target| status_help_key_for_choose_map_hover(target).unwrap_or_default();
    let align = |align: ShellAlign| Value::Int(align.0.into());
    let centred = align(ShellAlign::H_CENTER | ShellAlign::V_CENTER);
    let text = |id: u16, align| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, align)
    };

    let search = NodeSpec::new(NodeKind::Edit)
        .id(MAP_SEARCH.into())
        .with(Prop::HitRect, Value::Rect(RectPx::default()))
        .with(Prop::TextInset, Value::Rect(MAP_SEARCH_INSET));
    NodeSpec::new(NodeKind::Dialog)
        .child(search)
        .child(list(MODE_LIST))
        .child(list(MAP_LIST))

        .children(BUTTONS.map(|(id, _)| {
            NodeSpec::new(NodeKind::Button)
                .id(id.into())
                .with(Prop::Align, centred.clone())
        }))
        .child(
            NodeSpec::new(NodeKind::Text)
                .id(PREVIEW.into())
                .tooltip(help(ChooseMapHoverTarget::Preview0x468)),
        )

        .child(
            NodeSpec::new(NodeKind::Text)
                .id(STATUS_HELP.into())
                .tooltip(""),
        )
        .children(HEADINGS.map(|(id, ..)| text(id, centred.clone())))

        .child(text(AUTHOR, align(ShellAlign::H_CENTER)))
}

pub fn sync_page(
    controller: &mut DialogController,
    modal: &ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) -> Option<NodeId> {
    while controller.root_in(DIALOG).is_some() && controller.top_id() != Some(DIALOG) {
        controller.pop();
    }
    if controller.top_id() != Some(DIALOG) {
        controller.push(DIALOG);
    }
    controller.set_scale(layout.scale);
    let root = controller.root_in(DIALOG)?;
    let gui = controller.gui_mut();
    page::ensure_built(gui, root, spec);
    page::sync_rects(gui, root, |id| match id {
        MODE_LIST => Some(surface(layout.mode_list)),
        MAP_LIST => Some(surface(layout.map_list)),

        MAP_SEARCH => Some(layout.map_search),
        _ => layout.rects.get(id),
    });
    page::set(gui, root, MAP_SEARCH, Prop::HitRect, Value::Rect(layout.map_search));

    let search = Value::Text(modal.search.clone());
    if page::get(gui, root, MAP_SEARCH, Prop::Text) != Some(&search) {
        let end = Value::Int(modal.search.chars().count() as i32);
        page::set(gui, root, MAP_SEARCH, Prop::Text, search);
        page::set(gui, root, MAP_SEARCH, Prop::Caret, end);
    }
    let selected = |row: Option<usize>| Value::Int(row.map_or(-1, |row| row as i32));
    for (id, window, rows, top, chosen) in [
        (
            MODE_LIST,
            layout.mode_list,
            modal.mode_rows().len(),
            modal.mode_top_index,
            modal.selected_mode_row(),
        ),
        (
            MAP_LIST,
            layout.map_list,
            modal.map_row_count(),
            modal.map_top_index,
            modal.highlighted_filtered_index,
        ),
    ] {
        page::set(gui, root, id, Prop::HitRect, Value::Rect(window));
        page::set(gui, root, id, Prop::RowCount, Value::Int(rows as i32));
        page::set(gui, root, id, Prop::Top, Value::Int(top as i32));
        page::set(gui, root, id, Prop::Selected, selected(chosen));
    }
    for (id, button) in BUTTONS {
        page::set(
            gui,
            root,
            id,
            Prop::Enabled,
            Value::Bool(modal.button_enabled(button)),
        );
    }
    let search = gui.find_id(root, MAP_SEARCH.into());
    if search.is_some() && gui.focus() != search {
        controller.focus_edit(search);
    }
    Some(root)
}

pub fn search_input(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    (modes, records): (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
    event: jimao_gui::InputEvent,
) {
    if sync_page(controller, modal, layout).is_none() {
        return;
    }
    controller.on_input(event);
    controller.drain_events();
    let text = controller.text(DIALOG, MAP_SEARCH);
    modal.set_search(text, modes, records, layout);
    controller.set_text(DIALOG, MAP_SEARCH, &modal.search);
}

pub fn show_texts(
    controller: &mut DialogController,
    modal: &ChooseMapModalState,
    records: &[SkirmishScenarioRecord],
    sliding: bool,
    label: &dyn Fn(&str, &str) -> String,
) {
    let Some(root) = controller.root_in(DIALOG) else {
        return;
    };

    let favorite = match modal.favorite_button(records) {
        Some(true) => "JIM:RemoveFavorite",
        _ => "JIM:AddFavorite",
    };

    let author = modal
        .selected_record_index()
        .and_then(|index| records.get(index)?.author.as_deref())
        .map(str::trim)
        .filter(|author| !author.is_empty())
        .map(|author| crate::i18n::tr_fill("JIM:MapAuthor", &[("author", &author)]));
    let column = [
        (0x6C5, label("GUI:UseMap", "Use Map")),
        (0x5C0, label("GUI:Cancel", "Cancel")),
        (0x583, label("GUI:CreateRandomMap", "Create Random Map")),
        (0x7120, label(favorite, "")),
        (AUTHOR, author.unwrap_or_default()),
    ];
    let headings = HEADINGS.map(|(id, key, fallback)| (id, label(key, fallback)));
    let gui = controller.gui_mut();
    for (id, text) in headings
        .into_iter()
        .chain(column.map(|(id, text)| (id, if sliding { String::new() } else { text })))
    {
        page::set(gui, root, id, Prop::Text, Value::Text(text));
    }
}

pub fn shown_texts<'a>(
    controller: &'a DialogController,
    layout: &ChooseMapModalLayout,
) -> Vec<(&'a str, RectPx, bool)> {
    let Some(root) = controller.root_in(DIALOG) else {
        return Vec::new();
    };
    let gui = controller.gui();
    HEADINGS
        .map(|(id, ..)| (id, true))
        .into_iter()
        .chain([(AUTHOR, false)])
        .filter_map(|(id, centred)| match page::get(gui, root, id, Prop::Text) {
            Some(Value::Text(text)) if !text.is_empty() => {
                Some((text.as_str(), layout.rect(id), centred))
            }
            _ => None,
        })
        .collect()
}

pub fn text_shade(
    rect: RectPx,
    (w, h): (i32, i32),
    centred: bool,
    scale: ShellScale,
) -> RectPx {
    let pad = |authored: f32| (authored * scale.factor()).round() as i32;
    let (pad_x, pad_y) = (pad(8.0), pad(3.0));
    let (w, h) = (w.min(rect.w), h.min(rect.h));
    let x = rect.x + (rect.w - w) / 2;
    let y = rect.y + if centred { (rect.h - h) / 2 } else { 0 };
    RectPx::new(x - pad_x, y - pad_y, w + 2 * pad_x, h + 2 * pad_y)
}

pub fn close(controller: &mut DialogController) {
    while controller.root_in(DIALOG).is_some() {
        controller.pop();
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChooserInput {

    pub cues: Vec<PageCue>,

    pub rebuilt: bool,

    pub double_click: bool,

    pub activated: Option<ChooseMapModalButton>,
}

fn take_events(
    controller: &DialogController,
    events: Vec<PageEvent>,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    (modes, records): (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
    last_mode_row: &mut Option<usize>,
) -> ChooserInput {
    let mut out = ChooserInput::default();
    let Some(root) = controller.root_in(DIALOG) else {
        return out;
    };
    let gui = controller.gui();
    let top = |id| page::int(gui, root, id, Prop::Top).unwrap_or(0).max(0) as usize;
    for event in events {
        match event {
            PageEvent::Cue(cue) => out.cues.push(cue),
            PageEvent::Selected(MODE_LIST, row) => {
                out.rebuilt |=
                    modal.click_mode_row(row as usize, layout, modes, records, last_mode_row);
            }
            PageEvent::Selected(MAP_LIST, row) => {
                modal.highlighted_filtered_index = Some(row as usize)
            }
            PageEvent::Scrolled(MODE_LIST) => modal.mode_top_index = top(MODE_LIST),
            PageEvent::Scrolled(MAP_LIST) => modal.map_top_index = top(MAP_LIST),
            PageEvent::Activated(id) => out.activated = button_of(id),
            PageEvent::DoubleClicked(..) => out.double_click = true,
            _ => {}
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn pointer(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    lists: (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
    last_mode_row: &mut Option<usize>,
    at: Pointer,
    x: i32,
    y: i32,
) -> ChooserInput {

    #[cfg(target_os = "android")]
    if matches!(at, Pointer::Down) && layout.map_search.contains(x, y) {
        crate::util::android_ime::arm(DIALOG.0);
        crate::util::android_ime::request_show();
    }
    if sync_page(controller, modal, layout).is_none() {
        return ChooserInput::default();
    }
    let events = super::page::route(controller, at, x, y);
    take_events(controller, events, modal, layout, lists, last_mode_row)
}

pub fn poll(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) -> (bool, Option<crate::util::time::Instant>) {
    if controller.top_id() != Some(DIALOG) {
        return (false, None);
    }
    let next = controller.poll();
    let tops = (modal.mode_top_index, modal.map_top_index);
    let raw = controller.drain_events();
    let events = page::page_events(controller.gui(), raw);
    take_events(controller, events, modal, layout, (&[], &[]), &mut None);
    (tops != (modal.mode_top_index, modal.map_top_index), next)
}

pub(crate) fn wheel(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    (x, y): (i32, i32),
    lines: i32,
) -> bool {
    let id = if layout.map_list.contains(x, y) {
        MAP_LIST
    } else if layout.mode_list.contains(x, y) {
        MODE_LIST
    } else {
        return false;
    };
    if lines == 0 || modal.is_hidden() || modal.message_box.is_some()
        || controller.gui().pressed().is_some() || sync_page(controller, modal, layout).is_none()
    {
        return false;
    }
    let Some(node) = controller.control(DIALOG, id) else {
        return false;
    };
    let now = controller.now();
    let changed = controller.gui_mut().wheel_list(node, lines, now);
    let raw = controller.gui_mut().drain_events();
    let events = page::page_events(controller.gui(), raw);
    take_events(controller, events, modal, layout, (&[], &[]), &mut None);
    changed
}

pub fn hover_target(
    gui: &Gui,
    modal: &ChooseMapModalState,
    x: i32,
    y: i32,
) -> Option<ChooseMapHoverTarget> {
    let node = gui.hovered()?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    Some(match id {
        STATUS_HELP => ChooseMapHoverTarget::StatusHelp0x695,
        PREVIEW => ChooseMapHoverTarget::Preview0x468,
        MAP_LIST => ChooseMapHoverTarget::MapList0x553,
        MODE_LIST => {

            match gui
                .list_row_at(node, x, y)
                .and_then(|row| modal.mode_rows().get(row))
            {
                Some(mode) => ChooseMapHoverTarget::ModeListRow0x6eb { mode: *mode },
                None => ChooseMapHoverTarget::ModeList0x6eb,
            }
        }
        _ => ChooseMapHoverTarget::Button(button_of(id)?),
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChooserLook {
    pub mode_arrow: Option<ListScrollPart>,
    pub map_arrow: Option<ListScrollPart>,
    pub pressed: Option<ChooseMapModalButton>,
}

pub fn look(controller: &DialogController) -> ChooserLook {
    let Some(root) = controller.root_in(DIALOG) else {
        return ChooserLook::default();
    };
    let gui = controller.gui();
    let arrow = |id: u16| gui.list_view(gui.find_id(root, id.into())?)?.pressed;
    ChooserLook {
        mode_arrow: arrow(MODE_LIST),
        map_arrow: arrow(MAP_LIST),

        pressed: controller
            .pressed_node_in(DIALOG)
            .and_then(|node| button_of(u16::try_from(gui.id_of(node)?).ok()?)),
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::skirmish_shell::ChooseMapContext;

    #[test]
    fn map_browser_wheel_scrolls_only_the_list_under_the_pointer() {
        let layout = crate::ui::skirmish_shell::command::choose_map(800, 600);
        let mut modal =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 0, None, &[], &[], &layout);
        modal.filtered_record_indices = (0..80).collect();
        modal.highlighted_filtered_index = Some(0);
        let mut controller = DialogController::default();
        let (x, y) = (layout.map_list.x + 2, layout.map_list.y + 2);
        assert!(wheel(&mut controller, &mut modal, &layout, (x, y), -1));
        assert_eq!(modal.map_top_index, 3);
        assert_eq!(modal.mode_top_index, 0);
        assert_eq!(modal.highlighted_filtered_index, Some(0));
        assert!(!wheel(&mut controller, &mut modal, &layout, (0, 0), -1));
        assert!(wheel(&mut controller, &mut modal, &layout, (x, y), 1));
        assert_eq!(modal.map_top_index, 0);
    }
}
