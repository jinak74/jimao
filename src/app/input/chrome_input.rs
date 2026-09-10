use jimao_gui::{
    DialogId, Gui, InputEvent, InputResult, MouseButton as GuiButton, NodeId, NodeKind, Prop, Rect,
    Refused, UiEvent, Value,
};
use winit::event::MouseButton;

#[path = "command_bar_input.rs"]
mod command_bar;
pub(crate) use command_bar::{places as command_bar_places, tooltips as command_bar_tooltips};

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::sidebar_render::current_sidebar_view;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::render::retained_hud::PICTURE;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::{self, SidebarAction, SidebarPart, SidebarTab, SidebarView};

pub(crate) const ID_TAB_BASE: u16 = 0x00CB;
pub(crate) const ID_REPAIR: u16 = 0x0065;
pub(crate) const ID_SELL: u16 = 0x0066;
pub(crate) const ID_SCROLL_DOWN: u16 = 0x00C9;
pub(crate) const ID_DIPLOMACY: u16 = 0x00F2;
pub(crate) const ID_OPTIONS: u16 = 0x00F3;
pub(crate) const ID_SCROLL_UP: u16 = 0x00C8;

pub(crate) const ID_CAMEO_BASE: u16 = 1000;

const ID_TIMER_DOCK: u16 = 0x0200;

const ID_LAYOUT_BASE: u16 = 0x0300;
const LAYOUT_BUTTONS_MAX: usize = 0xE0;

const ID_SW_TOGGLE: u16 = 0x0600;
const ID_SW_BASE: u16 = 0x0700;

pub(crate) const HIT_SEED_AREA: i64 = 1024 * 768;

const LEFT: i32 = 1;
const RIGHT: i32 = 2;
const BOTH: i32 = LEFT | RIGHT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChromeRoute {

    NotConsumed,

    Consumed,

    Tactical,

    Minimap,
}

#[derive(Debug)]
pub(crate) struct ChromeNodes {
    pub(crate) layer: DialogId,

    serial: u64,

    sw_toggle: NodeId,
    sw_group: NodeId,

    sw_buttons: Vec<NodeId>,
    layout_group: NodeId,

    pub(crate) layout_buttons: Vec<NodeId>,
    pub(crate) timer_dock: NodeId,

    sidebar_parts: [NodeId; 19],
    pub(crate) tabs: [NodeId; 4],
    pub(crate) repair: NodeId,
    pub(crate) sell: NodeId,
    pub(crate) scroll_down: NodeId,
    pub(crate) scroll_up: NodeId,
    pub(crate) top: [NodeId; 2],

    pub(crate) tactical: NodeId,

    pub(crate) minimap: NodeId,
    cameo_group: NodeId,

    pub(crate) cameos: Vec<NodeId>,

    bar_base: NodeId,

    pub(crate) command_bar: [NodeId; 12],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ChromePaintNodes {

    pub(crate) tree: u64,

    pub(crate) sidebar_parts: [NodeId; 19],

    pub(crate) bar_parts: [NodeId; 1],

    pub(crate) bar_buttons: [NodeId; 12],
}

impl ChromeNodes {
    #[cfg(feature = "phobos")]
    fn sw_index(&self, button: NodeId) -> Option<usize> {
        self.sw_buttons.iter().position(|&node| node == button)
    }

    fn paint(&self) -> ChromePaintNodes {
        ChromePaintNodes {
            tree: self.serial,
            sidebar_parts: self.sidebar_parts,
            bar_parts: [self.bar_base],
            bar_buttons: self.command_bar,
        }
    }
}

#[derive(Debug, PartialEq)]
struct SyncKey {
    sw: SwPlaces,
    placement_revision: u64,
    frame: sidebar::SidebarFrame,
    command_bar_closed: bool,
    minimap: bool,
    timer: Option<Rect>,
    layout: Vec<Option<Rect>>,

    layout_parts: Vec<(String, NodeKind)>,
}

#[derive(Debug, Default)]
pub(crate) struct InGameChrome {
    nodes: Option<ChromeNodes>,
    key: Option<SyncKey>,

    hover_point: Option<(i32, i32)>,

    pub(crate) last_route: Option<NodeId>,

    pub(crate) last_fired: Option<(NodeId, bool)>,
}

impl InGameChrome {

    pub(crate) fn nodes<'a>(&'a self, gui: &Gui) -> Option<&'a ChromeNodes> {
        self.nodes
            .as_ref()
            .filter(|nodes| gui.chrome() == Some(nodes.layer))
    }
}

pub(crate) fn chrome(presentation: &MatchPresentationState) -> Option<(&Gui, &ChromeNodes)> {
    let gui = presentation.dialog_ui.gui();
    Some((gui, presentation.in_game_chrome.nodes(gui)?))
}

fn button(gui: &mut Gui, parent: NodeId, id: u16, buttons: i32) -> Result<NodeId, Refused> {
    let node = gui.create(NodeKind::Button, Some(parent))?;
    gui.set(node, Prop::Id, Value::Int(i32::from(id)))?;
    gui.set(node, Prop::Buttons, Value::Int(buttons))?;
    gui.set(node, Prop::Enabled, Value::Bool(false))?;
    Ok(node)
}

fn catcher(gui: &mut Gui, parent: NodeId) -> Result<NodeId, Refused> {
    let node = button(gui, parent, 0, BOTH)?;
    gui.set(node, Prop::Passthrough, Value::Bool(true))?;
    Ok(node)
}

fn drawn_button(gui: &mut Gui, parent: NodeId, id: u16, buttons: i32) -> Result<NodeId, Refused> {
    let node = button(gui, parent, id, buttons)?;
    gui.set(node, Prop::Art, Value::Text(PICTURE.to_owned()))?;
    Ok(node)
}

fn part_button(part: SidebarPart) -> Option<(u16, i32)> {
    Some(match part {
        SidebarPart::Buildings => (ID_TAB_BASE, LEFT),
        SidebarPart::Defenses => (ID_TAB_BASE + 1, LEFT),
        SidebarPart::Infantry => (ID_TAB_BASE + 2, LEFT),
        SidebarPart::Vehicles => (ID_TAB_BASE + 3, LEFT),
        SidebarPart::Repair => (ID_REPAIR, LEFT),
        SidebarPart::Sell => (ID_SELL, LEFT),

        SidebarPart::ScrollDown => (ID_SCROLL_DOWN, BOTH),
        SidebarPart::ScrollUp => (ID_SCROLL_UP, BOTH),
        SidebarPart::Diplomacy => (ID_DIPLOMACY, LEFT),
        SidebarPart::Options => (ID_OPTIONS, LEFT),
        _ => return None,
    })
}

const PRESS_ORDER: [SidebarPart; 10] = [
    SidebarPart::Buildings,
    SidebarPart::Defenses,
    SidebarPart::Infantry,
    SidebarPart::Vehicles,
    SidebarPart::Repair,
    SidebarPart::Sell,
    SidebarPart::ScrollDown,
    SidebarPart::ScrollUp,
    SidebarPart::Diplomacy,
    SidebarPart::Options,
];

fn build_sidebar(gui: &mut Gui, root: NodeId) -> Result<[NodeId; 19], Refused> {
    let sidebar = gui.create(NodeKind::Panel, Some(root))?;
    let mut parts = [sidebar; 19];
    let panels = SidebarPart::STOCK_ORDER
        .into_iter()
        .filter(|part| part_button(*part).is_none());
    for part in PRESS_ORDER.into_iter().chain(panels) {
        let node = match part_button(part) {
            Some((id, buttons)) => drawn_button(gui, sidebar, id, buttons)?,
            None => gui.create(NodeKind::Panel, Some(sidebar))?,
        };
        gui.set(node, Prop::Name, Value::Text(part.name().to_owned()))?;
        parts[part as usize] = node;
    }
    Ok(parts)
}

static BUILDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn build(gui: &mut Gui) -> Result<ChromeNodes, Refused> {
    let root = gui.create(NodeKind::Dialog, None)?;
    let layer = gui.push_chrome(root, HIT_SEED_AREA)?;
    let sw_toggle = button(gui, root, ID_SW_TOGGLE, LEFT)?;
    gui.set(sw_toggle, Prop::Opaque, Value::Bool(true))?;
    let sw_group = gui.create(NodeKind::Panel, Some(root))?;
    let layout_group = gui.create(NodeKind::Panel, Some(root))?;
    let timer_dock = button(gui, root, ID_TIMER_DOCK, LEFT)?;
    let sidebar_parts = build_sidebar(gui, root)?;
    let part = |part: SidebarPart| sidebar_parts[part as usize];
    let tabs = SidebarPart::TABS.map(part);
    let top = [part(SidebarPart::Diplomacy), part(SidebarPart::Options)];
    let tactical = catcher(gui, root)?;
    let minimap = catcher(gui, root)?;
    let cameo_group = gui.create(NodeKind::Panel, Some(root))?;
    let bar = gui.create(NodeKind::Panel, Some(root))?;
    gui.set(bar, Prop::Name, Value::Text("CommandBar".to_owned()))?;
    let bar_base = gui.create(NodeKind::Panel, Some(bar))?;
    let command_bar = command_bar::build(gui, bar)?;
    Ok(ChromeNodes {
        layer,
        serial: BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
        sw_toggle,
        sw_group,
        sw_buttons: Vec::new(),
        layout_group,
        layout_buttons: Vec::new(),
        timer_dock,
        sidebar_parts,
        tabs,
        repair: part(SidebarPart::Repair),
        sell: part(SidebarPart::Sell),
        scroll_down: part(SidebarPart::ScrollDown),
        scroll_up: part(SidebarPart::ScrollUp),
        top,
        tactical,
        minimap,
        cameo_group,
        cameos: Vec::new(),
        bar_base,
        command_bar,
    })
}

fn ensure<'a>(chrome: &'a mut InGameChrome, gui: &mut Gui) -> Option<&'a mut ChromeNodes> {
    if chrome.nodes(gui).is_none() {
        chrome.key = None;
        chrome.nodes = match build(gui) {
            Ok(nodes) => Some(nodes),
            Err(err) => {
                log::warn!("the match's chrome could not be built: {err:?}");
                None
            }
        };
    }
    chrome.nodes.as_mut()
}

pub(crate) fn build_for_match(presentation: &mut MatchPresentationState) {
    ensure(
        &mut presentation.in_game_chrome,
        presentation.dialog_ui.gui_mut(),
    );
}

pub(crate) fn paint_nodes(presentation: &mut MatchPresentationState) -> Option<ChromePaintNodes> {
    let gui = presentation.dialog_ui.gui_mut();
    Some(ensure(&mut presentation.in_game_chrome, gui)?.paint())
}

fn place(gui: &mut Gui, node: NodeId, rect: Option<Rect>, on: bool) {
    if let Some(rect) = rect {
        let _ = gui.set(node, Prop::HitRect, Value::Rect(rect));
    }
    let enabled = rect.is_some() && on;
    if gui.get(node, Prop::Enabled).ok().flatten() != Some(&Value::Bool(enabled)) {
        let _ = gui.set(node, Prop::Enabled, Value::Bool(enabled));
    }
}

fn rect_px(frame: sidebar::SidebarFrame, r: sidebar::Rect) -> Rect {
    let [x, y, w, h] = frame.rect_to_frame_px(r);
    Rect::new(x, y, w, h)
}

struct Places {

    tabs: [Option<(Rect, bool)>; 4],
    repair: Rect,
    sell: Rect,
    scroll_down: (Rect, bool),
    scroll_up: (Rect, bool),
    top: [Option<(Rect, bool)>; 2],
    tactical: Rect,
    minimap: Option<Rect>,
    cameos: Vec<Rect>,
    command_bar: command_bar::CommandBarPlaces,
    timer: Option<Rect>,
}

#[derive(Debug, Default, PartialEq)]
struct SwPlaces {
    toggle: Option<Rect>,
    buttons: Vec<Rect>,
}

#[cfg(feature = "phobos")]
fn sw_places(presentation: &MatchPresentationState) -> SwPlaces {
    let sw = &presentation.sw_sidebar;
    if !sw.ui.enabled {
        return SwPlaces::default();
    }
    let expanded = presentation.sidebar_projection.model.sw_sidebar_expanded();
    let has_toggle = crate::app::presentation::sw_sidebar::toggle_art(presentation).is_some();
    sw_layout_places(&sw.layout, expanded, has_toggle)
}

#[cfg(feature = "phobos")]
fn sw_layout_places(
    layout: &crate::ui::sw_sidebar::SwSidebarLayout,
    expanded: bool,
    has_toggle: bool,
) -> SwPlaces {
    SwPlaces {
        toggle: layout.toggle.filter(|_| has_toggle).map(cursor_rect),
        buttons: if expanded {
            layout
                .entries
                .iter()
                .map(|entry| cursor_rect(entry.rect))
                .collect()
        } else {
            Vec::new()
        },
    }
}

#[cfg(not(feature = "phobos"))]
fn sw_places(_: &MatchPresentationState) -> SwPlaces {
    SwPlaces::default()
}

#[cfg_attr(not(feature = "phobos"), allow(dead_code))]
fn cursor_rect(r: sidebar::Rect) -> Rect {
    let (x, y) = (r.x.ceil() as i32, r.y.ceil() as i32);
    Rect::new(
        x,
        y,
        (r.x + r.w).ceil() as i32 - x,
        (r.y + r.h).ceil() as i32 - y,
    )
}

fn places(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    view: &SidebarView,
) -> Places {
    let frame = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    );
    let tab = |i: usize| {
        view.tabs
            .get(i)
            .map(|t| (rect_px(frame, t.rect), t.disabled))
    };
    let top = |i: usize| {
        view.top_buttons
            .get(i)
            .map(|b| (rect_px(frame, b.rect), b.disabled))
    };

    let (x, y, w, h) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );

    let minimap = minimap_available(&match_state.match_presentation).then(|| {
        rect_px(
            frame,
            crate::app::presentation::sidebar_render::active_minimap_content_screen_rect(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            ),
        )
    });
    Places {
        tabs: [tab(0), tab(1), tab(2), tab(3)],
        repair: rect_px(frame, view.repair_button.rect),
        sell: rect_px(frame, view.sell_button.rect),
        scroll_down: (
            rect_px(frame, view.scroll_down_button.rect),
            view.scroll_down_button.disabled,
        ),
        scroll_up: (
            rect_px(frame, view.scroll_up_button.rect),
            view.scroll_up_button.disabled,
        ),
        top: [top(0), top(1)],
        tactical: Rect::new(x as i32, y as i32, w as i32, h as i32),
        minimap,
        cameos: view
            .items
            .iter()
            .map(|item| rect_px(frame, item.rect))
            .collect(),
        command_bar: command_bar::places(platform, renderer, frontend, match_state, persistence),
        timer: timer_rect(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
        ),
    }
}

fn minimap_available(presentation: &MatchPresentationState) -> bool {
    crate::app::presentation::sidebar_render::minimap_shown(presentation)
        && presentation.minimap.is_some()
}

fn timer_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> Option<Rect> {
    let rect = presentation.super_timer_dock.toggle_rect()?;
    let [left, top, _, _] = crate::app::presentation::field_parts::rect(
        platform,
        renderer,
        screen,
        presentation,
        persistence,
        crate::ui::field_layout::FieldPart::Timers,
    );
    Some(Rect::new(rect.x + left, rect.y + top, rect.w, rect.h))
}

fn layout_rects(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> Vec<Option<Rect>> {
    crate::app::presentation::layout_parts::placed(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        persistence,
    )
    .iter()
    .take(LAYOUT_BUTTONS_MAX)
    .map(|part| {
        (!part.group && !part.hidden).then(|| {
            let [x, y, w, h] = crate::app::presentation::layout_parts::click_rect(
                platform,
                renderer,
                &frontend.screen,
                &match_state.match_presentation,
                persistence,
                part,
            );
            Rect::new(x, y, w, h)
        })
    })
    .collect()
}

fn layout_parts(presentation: &MatchPresentationState) -> Vec<(String, NodeKind)> {
    use crate::ui::added_parts::AddedKind;
    presentation
        .added_parts
        .iter()
        .take(LAYOUT_BUTTONS_MAX)
        .map(|part| {
            let name = part
                .section
                .split_once('.')
                .map_or(part.section.as_str(), |(_, name)| name);
            let kind = match part.kind {
                AddedKind::Button { .. } => NodeKind::Button,
                AddedKind::Text { .. } => NodeKind::Text,
                AddedKind::Image { .. } => NodeKind::Image,
                AddedKind::Bar => NodeKind::Bar,
                AddedKind::List => NodeKind::List,
                AddedKind::Group { .. } | AddedKind::CameoGrid { .. } => NodeKind::Panel,
            };
            (name.to_owned(), kind)
        })
        .collect()
}

pub(crate) fn layout_part_node(
    presentation: &MatchPresentationState,
    index: usize,
) -> Option<(&Gui, NodeId)> {
    let (gui, nodes) = chrome(presentation)?;
    Some((gui, *nodes.layout_buttons.get(index)?))
}

fn sync_key(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> SyncKey {
    let presentation = &match_state.match_presentation;
    SyncKey {
        sw: sw_places(&match_state.match_presentation),
        placement_revision: presentation.sidebar_projection.placement_revision(),
        frame: crate::app::state::sidebar_frame(
            platform,
            persistence,
            renderer,
            &frontend.screen,
            &match_state.match_presentation.sidebar_layout_spec,
        ),
        command_bar_closed: presentation.sidebar_gadget_state.command_bar_closed,
        minimap: minimap_available(&match_state.match_presentation),
        timer: timer_rect(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
        ),
        layout: layout_rects(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            persistence,
        ),
        layout_parts: layout_parts(&match_state.match_presentation),
    }
}

fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    force: bool,
) -> bool {
    let Some(view) = match_state.match_presentation.sidebar_projection.view() else {
        return false;
    };
    let presentation = &match_state.match_presentation;
    let built = presentation
        .in_game_chrome
        .nodes(presentation.dialog_ui.gui())
        .is_some();
    let key = sync_key(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        persistence,
    );
    let changed = !built || presentation.in_game_chrome.key.as_ref() != Some(&key);
    if changed || force {
        let places = places(platform, renderer, frontend, match_state, persistence, view);
        let presentation = &mut match_state.match_presentation;
        let gui = presentation.dialog_ui.gui_mut();
        let Some(nodes) = ensure(&mut presentation.in_game_chrome, gui) else {
            return false;
        };
        write_places(gui, nodes, &places, &key);
        presentation.in_game_chrome.key = Some(key);
    }
    let point = match_state.input.cursor_px();
    let presentation = &mut match_state.match_presentation;
    if let Some((hovered, held)) = presentation.in_game_chrome.refresh_hover(
        &mut presentation.dialog_ui,
        point,
        changed || force,
    ) {
        if held.is_some() {
            publish_pressed_visuals(&mut match_state.match_presentation);
        }
        apply_cameo_hover_tooltip(&mut match_state.match_presentation, hovered);
    }
    true
}

impl InGameChrome {

    fn refresh_hover(
        &mut self,
        ui: &mut crate::ui::shell::controller::DialogController,
        point: (i32, i32),
        places_changed: bool,
    ) -> Option<(Option<NodeId>, Option<NodeId>)> {
        if ui.top_id().is_some() {
            self.hover_point = None;
            return None;
        }
        if !places_changed && self.hover_point == Some(point) {
            return None;
        }
        let layer = self.nodes(ui.gui())?.layer;
        let hovered = ui.gui().hovered_in(layer);
        let held = ui.gui().pressed_in(layer);
        let (x, y) = point;
        ui.chrome_input(InputEvent::PointerMove { x, y })?;
        self.hover_point = Some(point);
        Some((hovered, held))
    }
}

fn write_places(gui: &mut Gui, nodes: &mut ChromeNodes, places: &Places, key: &SyncKey) {
    write_sw(gui, nodes, &key.sw);
    for (node, tab) in nodes.tabs.iter().zip(places.tabs) {
        place(gui, *node, tab.map(|t| t.0), !tab.is_some_and(|t| t.1));
    }

    place(gui, nodes.repair, Some(places.repair), true);
    place(gui, nodes.sell, Some(places.sell), true);
    place(
        gui,
        nodes.scroll_down,
        Some(places.scroll_down.0),
        !places.scroll_down.1,
    );
    place(
        gui,
        nodes.scroll_up,
        Some(places.scroll_up.0),
        !places.scroll_up.1,
    );
    for (node, top) in nodes.top.iter().zip(places.top) {
        place(gui, *node, top.map(|t| t.0), !top.is_some_and(|t| t.1));
    }
    place(gui, nodes.tactical, Some(places.tactical), true);
    place(gui, nodes.minimap, places.minimap, true);
    write_cameos(gui, nodes, &places.cameos);
    command_bar::sync(gui, &nodes.command_bar, &places.command_bar);
    place(gui, nodes.timer_dock, places.timer, true);
    write_layout_buttons(gui, nodes, &key.layout, &key.layout_parts);
}

fn write_sw(gui: &mut Gui, nodes: &mut ChromeNodes, places: &SwPlaces) {
    place(gui, nodes.sw_toggle, places.toggle, true);
    while nodes.sw_buttons.len() < places.buttons.len() {
        let index = nodes.sw_buttons.len();
        let Ok(node) = button(gui, nodes.sw_group, ID_SW_BASE + index as u16, BOTH) else {
            break;
        };
        let _ = gui.set(node, Prop::PressActivates, Value::Bool(true));
        let _ = gui.set(node, Prop::Opaque, Value::Bool(true));
        nodes.sw_buttons.push(node);
    }
    for (index, node) in nodes.sw_buttons.iter().enumerate() {
        place(gui, *node, places.buttons.get(index).copied(), true);
    }
}

fn write_cameos(gui: &mut Gui, nodes: &mut ChromeNodes, rects: &[Rect]) {
    while nodes.cameos.len() < rects.len() {
        let slot = nodes.cameos.len();
        let Ok(node) = button(gui, nodes.cameo_group, ID_CAMEO_BASE + slot as u16, BOTH) else {
            break;
        };

        let _ = gui.set(node, Prop::PressActivates, Value::Bool(true));
        nodes.cameos.push(node);
    }
    for (slot, node) in nodes.cameos.iter().enumerate() {
        place(gui, *node, rects.get(slot).copied(), true);
    }
}

fn write_layout_buttons(
    gui: &mut Gui,
    nodes: &mut ChromeNodes,
    rects: &[Option<Rect>],
    parts: &[(String, NodeKind)],
) {
    let part = |index: usize| {
        parts
            .get(index)
            .map_or(("", NodeKind::Button), |(name, kind)| (name.as_str(), *kind))
    };
    let stale = nodes.layout_buttons.iter().enumerate().any(|(index, &node)| {
        let (name, kind) = part(index);
        let named = match gui.get(node, Prop::Name) {
            Ok(Some(Value::Text(own))) => own == name,
            Ok(_) => name.is_empty(),
            Err(_) => false,
        };
        index < parts.len() && (gui.tree().kind(node) != Ok(kind) || !named)
    });
    if nodes.layout_buttons.len() < rects.len() || stale {
        for node in nodes.layout_buttons.drain(..) {
            let _ = gui.remove(node);
        }
        let count = rects.len().max(parts.len());
        let mut made = Vec::with_capacity(count);
        for index in (0..count).rev() {
            let (name, kind) = part(index);
            let id = ID_LAYOUT_BASE + index as u16;
            let node = match kind {
                NodeKind::Button => button(gui, nodes.layout_group, id, LEFT),
                kind => gui.create(kind, Some(nodes.layout_group)).and_then(|node| {
                    gui.set(node, Prop::Id, Value::Int(i32::from(id)))?;
                    Ok(node)
                }),
            };
            let named = node.and_then(|node| {
                if !name.is_empty() {
                    gui.set(node, Prop::Name, Value::Text(name.to_owned()))?;
                }
                Ok(node)
            });
            match named {
                Ok(node) => made.push(node),
                Err(_) => break,
            }
        }
        made.reverse();

        if made.len() == count {
            nodes.layout_buttons = made;
        } else {
            for node in made {
                let _ = gui.remove(node);
            }
        }
    }
    for (index, node) in nodes.layout_buttons.iter().enumerate() {
        let rect = rects.get(index).copied().flatten();
        if part(index).1 == NodeKind::Button {
            place(gui, *node, rect, true);
        } else if let Some(rect) = rect {

            let _ = gui.set(*node, Prop::HitRect, Value::Rect(rect));
        }
    }
}

fn route(
    presentation: &mut MatchPresentationState,
    event: InputEvent,
) -> Option<(InputResult, Vec<UiEvent>, Option<NodeId>, Option<NodeId>)> {
    let layer = presentation
        .in_game_chrome
        .nodes(presentation.dialog_ui.gui())?
        .layer;
    let gui = presentation.dialog_ui.gui();
    let (hovered, held) = (gui.hovered_in(layer), gui.pressed_in(layer));
    let (result, events) = presentation.dialog_ui.chrome_input(event)?;
    Some((result, events, hovered, held))
}

pub(crate) fn mouse_button(
    state: &mut AppState,
    button: MouseButton,
    pressed: bool,
) -> ChromeRoute {
    if crate::app::input::campaign_input::is_locked(&state.match_state) {
        return ChromeRoute::Consumed;
    }

    if state.persistence.options_profile.right_click_orders
        && state
            .match_state
            .input
            .minimap_press_button()
            .is_some_and(|owner| owner != button)
    {
        return ChromeRoute::Consumed;
    }
    if !sync(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &state.persistence,
        true,
    ) {
        return ChromeRoute::NotConsumed;
    }
    let button = match button {
        MouseButton::Left => GuiButton::Left,
        MouseButton::Right => GuiButton::Right,
        _ => return ChromeRoute::NotConsumed,
    };

    let (x, y) = state.match_state.input.cursor_px();
    let event = match pressed {
        true => InputEvent::PointerDown { x, y, button },
        false => InputEvent::PointerUp { x, y, button },
    };
    let Some((result, events, hovered, held)) =
        route(&mut state.match_state.match_presentation, event)
    else {
        return ChromeRoute::NotConsumed;
    };
    let fired = events.iter().find_map(|event| match *event {
        UiEvent::Activated { node } => Some((node, false)),
        UiEvent::RightActivated { node } => Some((node, true)),
        _ => None,
    });
    let pressed_node = events.iter().find_map(|event| match *event {
        UiEvent::Pressed { node } => Some(node),
        _ => None,
    });
    let kept = &mut state.match_state.match_presentation.in_game_chrome;
    kept.last_route = result
        .passthrough
        .or(fired.map(|(node, _)| node))
        .or(pressed_node)
        .or(held);
    kept.last_fired = fired;
    let routed = classify(&state.match_state.match_presentation, result);
    if let Some((node, right)) = fired
        && !apply_sw(
            &mut state.platform,
            &state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            node,
            right,
        )
        && let Some(id) =
            chrome(&state.match_state.match_presentation).and_then(|(gui, _)| gui.id_of(node))
    {
        apply_result(state, id as u16, right);
    }
    publish_pressed_visuals(&mut state.match_state.match_presentation);
    apply_cameo_hover_tooltip(&mut state.match_state.match_presentation, hovered);
    routed
}

pub(crate) fn refresh(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> bool {
    sync(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        persistence,
        true,
    )
}

pub(crate) fn refresh_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) {
    if !crate::app::input::campaign_input::is_locked(match_state) {
        sync(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            persistence,
            false,
        );
    }
}

pub(crate) fn cancel(presentation: &mut MatchPresentationState) {
    presentation.in_game_chrome.hover_point = None;
    if let Some(layer) = presentation
        .in_game_chrome
        .nodes(presentation.dialog_ui.gui())
        .map(|nodes| nodes.layer)
    {
        presentation.dialog_ui.gui_mut().drop_pointer_in(layer);
    }
    publish_pressed_visuals(presentation);
}

fn classify(presentation: &MatchPresentationState, result: InputResult) -> ChromeRoute {
    let Some((_, nodes)) = chrome(presentation) else {
        return ChromeRoute::NotConsumed;
    };
    match result.passthrough {
        Some(node) if node == nodes.tactical => ChromeRoute::Tactical,
        Some(node) if node == nodes.minimap => ChromeRoute::Minimap,
        Some(_) => ChromeRoute::Consumed,
        None if result.consumed => ChromeRoute::Consumed,
        None => ChromeRoute::NotConsumed,
    }
}

pub(crate) fn control_at(presentation: &MatchPresentationState, x: i32, y: i32) -> bool {
    chrome(presentation).is_some_and(|(gui, nodes)| {
        gui.chrome_hit(x, y)
            .is_some_and(|node| node != nodes.tactical)
    })
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn touch_control_at(
    presentation: &MatchPresentationState,
    x: i32,
    y: i32,
) -> Option<crate::app::input::touch::TouchSurface> {
    use crate::app::input::touch::TouchSurface;
    let (gui, nodes) = chrome(presentation)?;
    let node = gui.chrome_hit(x, y)?;
    if node == nodes.minimap {
        return Some(TouchSurface::Minimap);
    }
    let secondary = matches!(
        gui.get(node, Prop::Buttons),
        Ok(Some(Value::Int(buttons))) if buttons & RIGHT != 0
    );
    (node != nodes.tactical).then_some(TouchSurface::Button { secondary })
}

pub(crate) fn hovered_cameo(presentation: &MatchPresentationState) -> Option<usize> {
    let (gui, nodes) = chrome(presentation)?;
    let hovered = gui.hovered_in(nodes.layer)?;
    nodes.cameos.iter().position(|&node| node == hovered)
}

#[cfg(feature = "phobos")]
pub(crate) fn hovered_sw_button(presentation: &MatchPresentationState) -> Option<usize> {
    let (gui, nodes) = chrome(presentation)?;
    let hovered = gui.hovered_in(nodes.layer)?;
    nodes.sw_index(hovered)
}

pub(crate) fn layout_button_pressed(presentation: &MatchPresentationState, index: usize) -> bool {
    chrome(presentation).is_some_and(|(gui, nodes)| {
        nodes
            .layout_buttons
            .get(index)
            .is_some_and(|&node| gui.shows_pressed_in(nodes.layer, node))
    })
}

pub(crate) fn is_layout_button(presentation: &MatchPresentationState, node: NodeId) -> bool {
    chrome(presentation).is_some_and(|(_, nodes)| nodes.layout_buttons.contains(&node))
}

fn apply_cameo_hover_tooltip(presentation: &mut MatchPresentationState, before: Option<NodeId>) {
    let Some((gui, nodes)) = chrome(presentation) else {
        return;
    };
    let after = gui.hovered_in(nodes.layer);
    if after == before {
        return;
    }
    let is_cameo = |node: Option<NodeId>| node.is_some_and(|node| nodes.cameos.contains(&node));
    let (entered_cameo, left_cameo) = (is_cameo(after), is_cameo(before));
    let tooltips = &mut presentation.tooltips;
    if entered_cameo {
        tooltips.set_delay_override(Some(0));
    } else if left_cameo {
        tooltips.set_delay_override(None);
    }
}

fn play_gui_tab_sound(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    crate::app::App::play_shell_rules_sound(
        frontend,
        match_state,
        process_assets,
        sfx_player,
        |rules| rules.general.gui_tab_sound.as_deref(),
    );
}

pub(crate) fn play_gui_main_button_sound(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    crate::app::App::play_shell_rules_sound(
        frontend,
        match_state,
        process_assets,
        sfx_player,
        |rules| rules.general.gui_main_button_sound.as_deref(),
    );
}

fn apply_result(state: &mut AppState, id: u16, right: bool) {
    if command_bar::apply(
        &mut state.platform,
        &mut state.renderer,
        &state.diag,
        &mut state.frontend,
        &mut state.match_state,
        &mut state.process_assets,
        &mut state.audio,
        &mut state.persistence,
        id,
        right,
    ) {
        return;
    }
    let (side2_tiles, cameos) = current_sidebar_view(&state.match_state.match_presentation)
        .map_or((0, 0), |view| {
            (view.layout.side2_tile_count, view.items.len())
        });

    let stock = match id {
        ID_DIPLOMACY => Some(sidebar::SidebarPart::Diplomacy),
        ID_OPTIONS => Some(sidebar::SidebarPart::Options),
        ID_REPAIR => Some(sidebar::SidebarPart::Repair),
        ID_SELL => Some(sidebar::SidebarPart::Sell),
        ID_SCROLL_DOWN => Some(sidebar::SidebarPart::ScrollDown),
        ID_SCROLL_UP => Some(sidebar::SidebarPart::ScrollUp),
        _ => None,
    };
    if let Some(command) = stock
        .and_then(|part| state.match_state.match_presentation.stock_parts.commands[part as usize])
    {
        crate::app::presentation::layout_parts::run(state, command, right);
        return;
    }
    match id {
        ID_TIMER_DOCK => state
            .match_state
            .match_presentation
            .super_timer_dock
            .toggle(),
        _ if (ID_LAYOUT_BASE..ID_LAYOUT_BASE + LAYOUT_BUTTONS_MAX as u16).contains(&id) => {
            crate::app::presentation::layout_parts::clicked(
                state,
                usize::from(id - ID_LAYOUT_BASE),
                right,
            );
        }
        _ if (ID_TAB_BASE..ID_TAB_BASE + 4).contains(&id) => {
            let tab = SidebarTab::all()[(id - ID_TAB_BASE) as usize];
            crate::app::input::dispatch::apply_sidebar_action(
                &mut state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                SidebarAction::SelectTab(tab),
            );
            play_gui_tab_sound(
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
        }
        ID_DIPLOMACY => {
            crate::app::input::dispatch::apply_sidebar_action(
                &mut state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                SidebarAction::OpenDiplomacy,
            );
        }
        ID_OPTIONS => {
            crate::app::input::dispatch::apply_sidebar_action(
                &mut state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                SidebarAction::OpenPauseMenu,
            );
        }
        ID_REPAIR => {
            crate::app::input::dispatch::apply_sidebar_action(
                &mut state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                SidebarAction::ToggleRepairMode,
            );
            play_gui_main_button_sound(
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
        }
        ID_SELL => {
            crate::app::input::dispatch::apply_sidebar_action(
                &mut state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                SidebarAction::ToggleSellMode,
            );
            play_gui_main_button_sound(
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
        }

        ID_SCROLL_DOWN | ID_SCROLL_UP => {
            let presentation = &mut state.match_state.match_presentation;
            let queued = presentation.sidebar_projection.model.queue_scroll(
                presentation.active_sidebar_tab,
                id == ID_SCROLL_DOWN,
                side2_tiles,
                side2_tiles,
            );
            crate::app::App::play_shell_rules_sound(
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                |rules| {
                    if queued {
                        rules.general.gui_tab_sound.as_deref()
                    } else {
                        rules.general.scold_sound.as_deref()
                    }
                },
            );
        }

        _ if (ID_CAMEO_BASE..ID_CAMEO_BASE.saturating_add(cameos as u16)).contains(&id) => {
            let slot = (id - ID_CAMEO_BASE) as usize;
            let shift = crate::app::input::dispatch::is_shift_held(&state.match_state.input);
            let action = current_sidebar_view(&state.match_state.match_presentation)
                .and_then(|view| view.items.get(slot))
                .map(|item| crate::ui::sidebar::hit_test_item(item, right, shift));
            if let Some(action) = action {
                crate::app::input::dispatch::apply_sidebar_action(
                    &mut state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &mut state.persistence,
                    action,
                );
            }
        }
        _ => {}
    }
}

#[cfg(feature = "phobos")]
fn apply_sw(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    persistence: &mut PersistenceState,
    node: NodeId,
    right: bool,
) -> bool {
    let Some((_, nodes)) = chrome(&match_state.match_presentation) else {
        return false;
    };
    if node == nodes.sw_toggle {
        if !right {
            crate::app::presentation::sw_sidebar::toggle(&mut match_state.match_presentation);
            play_gui_main_button_sound(
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
            );
        }
        return true;
    }
    let Some(index) = nodes.sw_index(node) else {
        return false;
    };
    let section = match_state
        .match_presentation
        .sw_sidebar
        .entries
        .get(index)
        .map(|entry| entry.type_id.clone());
    if let Some(section) = section {
        crate::app::input::dispatch::apply_sidebar_action(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            SidebarAction::SuperWeaponPress { section, right },
        );
    }
    true
}

#[cfg(not(feature = "phobos"))]
fn apply_sw(
    _: &mut PlatformState,
    _: &RendererState,
    _: &crate::app::diagnostics::state::DiagnosticsState,
    _: &mut FrontendState,
    _: &mut MatchState,
    _: &ProcessAssets,
    _: &mut crate::app::audio_runtime::AppAudioRuntime,
    _: &mut PersistenceState,
    _: NodeId,
    _: bool,
) -> bool {
    false
}

fn publish_pressed_visuals(presentation: &mut MatchPresentationState) {
    let looks = chrome(presentation).map(|(gui, nodes)| {
        let pressed = |node: NodeId| gui.shows_pressed_in(nodes.layer, node);
        (
            pressed(nodes.scroll_down),
            pressed(nodes.scroll_up),
            nodes.top.map(pressed),
            nodes.command_bar.map(pressed),
        )
    });
    let (down, up, top, bar) = looks.unwrap_or_default();
    command_bar::publish(presentation, bar);
    let gs = &mut presentation.sidebar_gadget_state;
    gs.scroll_down_pressed = down;
    gs.scroll_up_pressed = up;
    gs.top_pressed = top;
}

#[cfg(test)]
pub(crate) fn test_layer() -> (Gui, ChromeNodes) {
    let mut gui = Gui::new(1024);
    let nodes = build(&mut gui).expect("the chrome fits the budget");
    (gui, nodes)
}

#[cfg(test)]
pub(crate) fn paint_nodes_of(nodes: &ChromeNodes) -> ChromePaintNodes {
    nodes.paint()
}

#[cfg(test)]
pub(crate) fn rect_of(gui: &Gui, node: NodeId) -> Option<Rect> {
    match gui.get(node, Prop::HitRect) {
        Ok(Some(Value::Rect(rect))) => Some(*rect),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn enabled(gui: &Gui, node: NodeId) -> bool {
    !matches!(gui.get(node, Prop::Enabled), Ok(Some(Value::Bool(false))))
}

#[cfg(test)]
pub(crate) fn edge(
    gui: &mut Gui,
    x: i32,
    y: i32,
    button: GuiButton,
    pressed: bool,
) -> (InputResult, Vec<(u16, bool)>) {
    gui.input(InputEvent::PointerMove { x, y }, 0);
    let event = match pressed {
        true => InputEvent::PointerDown { x, y, button },
        false => InputEvent::PointerUp { x, y, button },
    };
    let result = gui.input(event, 0);
    let events = gui.drain_events();
    let fired = events
        .into_iter()
        .filter_map(|event| match event {
            UiEvent::Activated { node } => Some((node, false)),
            UiEvent::RightActivated { node } => Some((node, true)),
            _ => None,
        })
        .filter_map(|(node, right)| Some((u16::try_from(gui.id_of(node)?).ok()?, right)))
        .collect();
    (result, fired)
}

#[cfg(test)]
pub(crate) fn press_cameo(rects: &[Rect], x: i32, y: i32, right: bool) -> Option<(usize, bool)> {
    let (mut gui, mut nodes) = test_layer();
    write_cameos(&mut gui, &mut nodes, rects);
    let button = if right {
        GuiButton::Right
    } else {
        GuiButton::Left
    };
    let (result, fired) = edge(&mut gui, x, y, button, true);
    assert!(result.consumed && result.passthrough.is_none());
    assert_eq!(
        gui.pressed_in(nodes.layer),
        None,
        "a cameo takes no capture"
    );
    let (release, again) = edge(&mut gui, x, y, button, false);
    assert!(
        again.is_empty() && !release.consumed,
        "the UP edge fires no other entry"
    );
    let &[(id, right)] = fired.as_slice() else {
        return None;
    };
    Some((usize::from(id.checked_sub(ID_CAMEO_BASE)?), right))
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn timer_arrow_takes_its_click_ahead_of_tactical_orders() {
        let (mut gui, nodes) = test_layer();
        place(&mut gui, nodes.tactical, Some(r(0, 0, 800, 600)), true);
        place(&mut gui, nodes.timer_dock, Some(r(780, 500, 16, 14)), true);
        let (press, _) = edge(&mut gui, 785, 505, GuiButton::Left, true);
        assert_eq!(press.passthrough, None, "the arrow, not the battlefield");
        assert_eq!(gui.pressed_in(nodes.layer), Some(nodes.timer_dock));
        assert_eq!(
            edge(&mut gui, 785, 505, GuiButton::Left, false).1,
            [(ID_TIMER_DOCK, false)]
        );
        assert_eq!(gui.pressed_in(nodes.layer), None);
        place(&mut gui, nodes.timer_dock, None, true);
        assert!(!enabled(&gui, nodes.timer_dock));
    }

    #[test]
    fn a_layout_button_takes_its_click_ahead_of_tactical_orders() {
        let (mut gui, mut nodes) = test_layer();
        place(&mut gui, nodes.tactical, Some(r(0, 0, 800, 600)), true);

        write_layout_buttons(&mut gui, &mut nodes, &[None, Some(r(20, 100, 60, 17))], &[]);
        let hit = |gui: &Gui, x, y| gui.chrome_hit(x, y).filter(|n| *n != nodes.tactical);
        assert!(hit(&gui, 25, 105).is_some());
        assert!(hit(&gui, 400, 300).is_none());
        let (press, _) = edge(&mut gui, 30, 108, GuiButton::Left, true);
        assert_eq!(press.passthrough, None);
        assert_eq!(gui.pressed_in(nodes.layer), Some(nodes.layout_buttons[1]));
        assert_eq!(
            edge(&mut gui, 30, 108, GuiButton::Left, false).1,
            [(ID_LAYOUT_BASE + 1, false)]
        );

        let (press, _) = edge(&mut gui, 300, 300, GuiButton::Left, true);
        assert_eq!(press.passthrough, Some(nodes.tactical));
        edge(&mut gui, 300, 300, GuiButton::Left, false);

        write_layout_buttons(&mut gui, &mut nodes, &[None, None], &[]);
        let (press, _) = edge(&mut gui, 30, 108, GuiButton::Left, true);
        assert_eq!(press.passthrough, Some(nodes.tactical));
    }

    #[test]
    fn a_later_layout_button_comes_first_as_the_gadget_list_had_it() {
        let (mut gui, mut nodes) = test_layer();
        write_layout_buttons(&mut gui, &mut nodes, &[Some(r(0, 0, 50, 20))], &[]);
        write_layout_buttons(
            &mut gui,
            &mut nodes,
            &[Some(r(0, 0, 50, 20)), Some(r(0, 0, 50, 20))],
            &[],
        );
        edge(&mut gui, 5, 5, GuiButton::Left, true);
        assert_eq!(gui.pressed_in(nodes.layer), Some(nodes.layout_buttons[1]));
    }

    #[test]
    fn cancelled_pointer_capture_cannot_fire_a_delayed_release() {
        let (mut gui, nodes) = test_layer();
        place(&mut gui, nodes.repair, Some(r(0, 0, 20, 20)), true);
        assert!(edge(&mut gui, 8, 8, GuiButton::Left, true).1.is_empty());
        assert_eq!(gui.pressed_in(nodes.layer), Some(nodes.repair));
        gui.drop_pointer_in(nodes.layer);
        assert_eq!(gui.pressed_in(nodes.layer), None);
        assert!(!gui.shows_pressed_in(nodes.layer, nodes.repair));
        assert!(edge(&mut gui, 8, 8, GuiButton::Left, false).1.is_empty());
        edge(&mut gui, 8, 8, GuiButton::Left, true);
        assert_eq!(
            edge(&mut gui, 8, 8, GuiButton::Left, false).1,
            [(ID_REPAIR, false)]
        );
    }

    #[test]
    fn cameos_fire_on_the_press_with_their_slot_and_button() {
        let rects = [r(600, 200, 60, 48), r(660, 200, 60, 48)];
        assert_eq!(press_cameo(&rects, 670, 210, false), Some((1, false)));
        assert_eq!(press_cameo(&rects, 610, 210, true), Some((0, true)));
    }

    #[test]
    fn a_parked_pointer_follows_new_cameos_without_transferring_its_held_press() {
        let mut ui = crate::ui::shell::controller::DialogController::default();
        let mut chrome = InGameChrome::default();
        let nodes = ensure(&mut chrome, ui.gui_mut()).unwrap();
        let (layer, repair) = (nodes.layer, nodes.repair);
        let rect = r(10, 20, 60, 48);
        place(ui.gui_mut(), repair, Some(rect), true);
        let point = (15, 25);
        chrome.refresh_hover(&mut ui, point, true);
        ui.chrome_input(InputEvent::PointerDown {
            x: 15,
            y: 25,
            button: GuiButton::Left,
        });
        assert!(ui.gui().shows_pressed_in(layer, repair));

        let nodes = ensure(&mut chrome, ui.gui_mut()).unwrap();
        place(ui.gui_mut(), repair, Some(r(90, 20, 60, 48)), true);
        write_cameos(ui.gui_mut(), nodes, &[rect]);
        let cameo = nodes.cameos[0];
        chrome.refresh_hover(&mut ui, point, true);
        assert_eq!(ui.gui().hovered_in(layer), Some(cameo));
        assert_eq!(ui.gui().pressed_in(layer), Some(repair));
        assert!(!ui.gui().shows_pressed_in(layer, repair));
        let (_, events) = ui
            .chrome_input(InputEvent::PointerUp {
                x: 15,
                y: 25,
                button: GuiButton::Left,
            })
            .unwrap();
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, UiEvent::Activated { .. }))
        );
    }

    #[test]
    fn the_cameo_pool_keeps_its_tail_off_the_pointer() {
        let (mut gui, mut nodes) = test_layer();
        write_cameos(&mut gui, &mut nodes, &[r(0, 0, 60, 48), r(60, 0, 60, 48)]);
        write_cameos(&mut gui, &mut nodes, &[r(0, 0, 60, 48)]);
        assert_eq!(nodes.cameos.len(), 2, "never shrunk");
        assert!(!enabled(&gui, nodes.cameos[1]));
        assert!(edge(&mut gui, 70, 5, GuiButton::Left, true).1.is_empty());
    }

    #[test]
    fn the_superweapon_column_fires_its_buttons_on_the_press_and_its_toggle_on_the_release() {
        let (mut gui, mut nodes) = test_layer();
        place(&mut gui, nodes.tactical, Some(r(0, 0, 800, 600)), true);
        let column = |expanded: bool| SwPlaces {
            toggle: Some(r(0, 0, 10, 10)),
            buttons: if expanded {
                vec![r(10, 20, 60, 48)]
            } else {
                Vec::new()
            },
        };
        write_sw(&mut gui, &mut nodes, &column(true));
        let sw = ID_SW_BASE;
        assert_eq!(
            edge(&mut gui, 15, 25, GuiButton::Right, true).1,
            [(sw, true)]
        );
        let (release, fired) = edge(&mut gui, 15, 25, GuiButton::Right, false);
        assert!(fired.is_empty() && release.consumed && release.passthrough.is_none());
        assert_eq!(
            edge(&mut gui, 15, 25, GuiButton::Left, true).1,
            [(sw, false)]
        );
        edge(&mut gui, 15, 25, GuiButton::Left, false);

        assert!(edge(&mut gui, 5, 5, GuiButton::Left, true).1.is_empty());
        assert_eq!(
            edge(&mut gui, 5, 5, GuiButton::Left, false).1,
            [(ID_SW_TOGGLE, false)]
        );

        edge(&mut gui, 5, 5, GuiButton::Left, true);
        assert!(
            edge(&mut gui, 300, 300, GuiButton::Left, false)
                .1
                .is_empty()
        );

        let (press, fired) = edge(&mut gui, 5, 5, GuiButton::Right, true);
        assert!(fired.is_empty() && press.consumed && press.passthrough.is_none());
        let (release, fired) = edge(&mut gui, 5, 5, GuiButton::Right, false);
        assert!(fired.is_empty() && release.consumed && release.passthrough.is_none());

        write_sw(&mut gui, &mut nodes, &column(false));
        let (press, _) = edge(&mut gui, 15, 25, GuiButton::Left, true);
        assert_eq!(press.passthrough, Some(nodes.tactical));
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn the_257th_drawn_superweapon_owns_its_press_over_the_battlefield() {
        let settings = crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi {
            enabled: true,
            pyramid: false,
            ..Default::default()
        };
        let weapons: Vec<_> = (0..257).map(|i| format!("Power{i}")).collect();
        let layout =
            crate::ui::sw_sidebar::compute_layout(settings, &weapons, 1080, 0, 0, None, true);
        let last = cursor_rect(layout.entries[256].rect);
        let (mut gui, mut nodes) = test_layer();
        place(&mut gui, nodes.tactical, Some(r(0, 0, 1920, 1080)), true);
        write_sw(
            &mut gui,
            &mut nodes,
            &sw_layout_places(&layout, true, false),
        );
        let press = gui.input(
            InputEvent::PointerDown {
                x: last.x,
                y: last.y,
                button: GuiButton::Left,
            },
            0,
        );
        assert!(press.consumed && press.passthrough.is_none());
        let fired = gui
            .drain_events()
            .into_iter()
            .find_map(|event| match event {
                UiEvent::Activated { node } => Some(node),
                _ => None,
            })
            .unwrap();
        assert_eq!(nodes.sw_index(fired), Some(256));

        let cameo = button(&mut gui, nodes.cameo_group, ID_SW_BASE + 256, BOTH).unwrap();
        assert_eq!(gui.id_of(cameo), gui.id_of(fired));
        assert_eq!(nodes.sw_index(cameo), None);
    }

    #[test]
    fn a_layout_rect_holds_the_cursor_pixels_from_its_edge_to_before_its_far_edge() {
        let rect = |x, y, w, h| sidebar::Rect { x, y, w, h };
        assert_eq!(cursor_rect(rect(10.0, 20.0, 60.0, 48.0)), r(10, 20, 60, 48));

        assert_eq!(cursor_rect(rect(10.5, 20.0, 60.0, 48.0)), r(11, 20, 60, 48));
    }

    const NATIVE_SIZES: [(sidebar::SidebarTheme, NativeSizes); 3] = [
        (sidebar::SidebarTheme::Allied, ALLIED_SIZES),
        (sidebar::SidebarTheme::Soviet, SOVIET_SIZES),
        (sidebar::SidebarTheme::Yuri, SOVIET_SIZES),
    ];

    type NativeSizes = [[f32; 2]; 5];
    const ALLIED_SIZES: NativeSizes = [
        [28.0, 27.0],
        [64.0, 31.0],
        [64.0, 31.0],
        [46.0, 25.0],
        [72.0, 18.0],
    ];
    const SOVIET_SIZES: NativeSizes = [
        [32.0, 28.0],
        [52.0, 32.0],
        [52.0, 32.0],
        [46.0, 25.0],
        [72.0, 22.0],
    ];

    #[test]
    fn a_press_where_sidebar_buttons_overlap_goes_by_the_gadget_order() {
        use crate::ui::match_layout::MatchLayoutFile;
        use crate::ui::sidebar::{SidebarChromeLayoutSpec, SidebarFrame};
        let file = MatchLayoutFile::from_bytes(
            crate::test_fixture::text("src/ui/fixtures/jimui.ini").as_bytes(),
        );
        let mut overlaps = 0;
        for (theme, [tab, repair, sell, scroll, top]) in NATIVE_SIZES {
            for side in [None, Some("GDI"), Some("Nod"), Some("ThirdSide")] {
                for gdi_positions in [true, false] {
                    let mut spec =
                        SidebarChromeLayoutSpec::for_theme_and_positions(theme, gdi_positions);
                    let layout = side.and_then(|side| file.for_side(Some(side), gdi_positions));
                    if let Some(layout) = layout {
                        layout.apply_to_sidebar(&mut spec);
                    }
                    let frame = SidebarFrame::for_layout(800, 600, 100, &spec);
                    let view = sidebar::build_sidebar_view_with_spec(
                        spec,
                        frame,
                        SidebarTab::Building,
                        0,
                        0,
                        0,
                        Some(tab),
                        &[],
                        &[],
                        &[],
                        None,
                        None,
                        &[],
                        &sidebar::gadget_flash::SidebarGadgetState::new(),
                        Some(repair),
                        Some(sell),
                        Some(scroll),
                        Some(scroll),
                        [Some(top); 2],
                        &sidebar::cameo_order::CameoStrips::default(),
                    );
                    let (mut gui, nodes) = test_layer();
                    let hits: Vec<(NodeId, Rect)> = PRESS_ORDER
                        .into_iter()
                        .filter_map(|part| {
                            let rect = rect_px(frame, view.button(part)?.0);
                            (rect.w > 0 && rect.h > 0)
                                .then_some((nodes.sidebar_parts[part as usize], rect))
                        })
                        .collect();
                    for &(node, rect) in &hits {
                        place(&mut gui, node, Some(rect), true);
                    }
                    let case = format!("{theme:?} {side:?} gdi={gdi_positions}");
                    for (at, &(_, rect)) in hits.iter().enumerate() {
                        for &(_, other) in &hits[at + 1..] {
                            let both = rect.intersect(other);
                            if both.w <= 0 || both.h <= 0 {
                                continue;
                            }
                            overlaps += 1;
                            let first = hits
                                .iter()
                                .find(|(_, rect)| rect.contains(both.x, both.y))
                                .map(|(node, _)| *node);
                            edge(&mut gui, both.x, both.y, GuiButton::Left, true);
                            assert_eq!(gui.pressed_in(nodes.layer), first, "{case}");
                            edge(&mut gui, both.x, both.y, GuiButton::Left, false);
                        }
                    }
                }
            }
        }
        assert!(overlaps > 0, "the Soviet tabs overlap on the GDI table");
    }

    #[test]
    fn the_radar_catcher_frees_its_capture_on_the_right_release() {
        let (mut gui, nodes) = test_layer();
        place(&mut gui, nodes.minimap, Some(r(600, 20, 160, 120)), true);
        let (press, _) = edge(&mut gui, 650, 50, GuiButton::Right, true);
        assert_eq!(press.passthrough, Some(nodes.minimap));
        let (release, _) = edge(&mut gui, 650, 50, GuiButton::Right, false);
        assert_eq!(release.passthrough, Some(nodes.minimap));
        assert_eq!(gui.pressed_in(nodes.layer), None);
    }
}
