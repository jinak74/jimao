use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::util::time::Instant;

use anyhow::Result;

use jimao_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::app::frontend::main_menu_shell_render::{
    push_family_list_backing, shell_parent_background_instances,
    shell_reveal_path_a,
};
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_pass::{
    ShellComposition, TexturedDraw, encode_shell_pass, software_cursor,
};
use crate::app::frontend::shell_transition::{ColumnDraw, ShellSlideKind};
use crate::app::frontend::skirmish_shell_render::gui_paint::{ButtonArt, GuiStyle, paint_gui_ids};
use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::shell_paint::{self, CURSOR_DEPTH, PaintLabel, SHELL_TEXT_RGB_ENABLED};
use crate::ui::campaign_shell::{CampaignMenu, CampaignShellState};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page::{self, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::static_reveal::Kind1RevealWindow;
use crate::ui::shell::static_reveal::PresentedKind1Static;

pub(crate) enum MenuPageRenderResult {
    Rendered,
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FamilyPage {
    MoviesAndCredits,
    Campaign,
}

impl FamilyPage {
    pub(crate) fn menu_page(frontend: &FrontendState) -> Option<Self> {
        if frontend.screen != crate::ui::game_screen::GameScreen::MainMenu {
            return None;
        }

        if frontend.fullscreen_movie.is_some() || frontend.credits_roll.is_some() {
            return None;
        }
        match frontend.shell_route {
            ShellRoute::MoviesAndCredits => Some(Self::MoviesAndCredits),
            _ => None,
        }
    }

    pub(crate) fn spec(self) -> &'static MenuPageSpec {
        match self {
            Self::MoviesAndCredits => &crate::ui::movies_credits_shell::MOVIES_CREDITS_PAGE,
            Self::Campaign => &crate::ui::campaign_shell::CAMPAIGN_PAGE,
        }
    }

    pub(crate) fn dialog(self) -> DialogResourceId {
        self.spec().dialog
    }

    pub(crate) fn nodes(self, campaign: &CampaignMenu) -> jimao_gui::NodeSpec {
        match self {
            Self::Campaign => crate::ui::campaign_shell::nodes(campaign),
            _ => self.spec().nodes(),
        }
    }

    pub(crate) fn layout(self, gpu: &GpuContext, wide_main_menu: bool) -> MenuPageLayout {
        match self {
            Self::MoviesAndCredits => {
                shell_layout::movie_page_layout(gpu, self.spec(), wide_main_menu)
            }
            Self::Campaign => shell_layout::campaign_layout(gpu, wide_main_menu).page,
        }
    }

    pub(crate) fn enabled(self, campaign: Option<&CampaignShellState>) -> Option<(u16, bool)> {
        match self {
            Self::Campaign => campaign.and_then(CampaignShellState::enabled),
            Self::MoviesAndCredits => None,
        }
    }

    fn reads(self, controller: &crate::ui::shell::controller::DialogController) -> bool {
        controller.top_id() == Some(self.dialog())
    }

    pub(crate) fn status_key(self, shell_controller: &DialogController) -> Option<String> {
        let controller = shell_controller;
        self.reads(controller)
            .then(|| menu_page::hovered_help(controller, self.dialog()))
            .flatten()
    }

    pub(crate) fn tree(
        self,
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        wide_main_menu: bool,
    ) -> Option<(Gui, NodeId)> {
        let layout = self.layout(gpu, wide_main_menu);
        let saved_game = self == Self::Campaign;
        let campaign = (self == Self::Campaign).then(|| {
            shell_layout::campaign_layout(gpu, wide_main_menu).with_saved_game_button(saved_game)
        });
        let stock = CampaignMenu::Stock;
        let menu = (frontend.campaign.as_ref()).map_or(&stock, CampaignShellState::menu);
        let rect_of = |id| match &campaign {
            Some(campaign) => campaign.control_rect(menu, id),
            None => layout.button_rect(id),
        };
        let enabled = self.enabled(frontend.campaign.as_ref());
        page_tree(
            &mut frontend.shell_controller,
            self.dialog(),
            || crate::ui::campaign_shell::headquarters_nodes(self.nodes(menu), saved_game),
            rect_of,
            enabled.as_slice(),
        )
    }
}

pub(crate) fn page_tree(
    shell_controller: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    enabled: &[(u16, bool)],
) -> Option<(Gui, NodeId)> {
    use crate::ui::shell::page;
    let controller = shell_controller;
    if controller.root_in(dialog).is_some() {
        menu_page::sync_nodes(controller, dialog, nodes, rect_of, enabled);
        return None;
    }
    let mut gui = Gui::new(64);
    let root = gui.create(NodeKind::Dialog, None).ok()?;
    page::ensure_built(&mut gui, root, nodes);
    page::sync_rects(&mut gui, root, rect_of);
    for &(id, on) in enabled {
        page::set(&mut gui, root, id, Prop::Enabled, Value::Bool(on));
    }
    Some((gui, root))
}

#[derive(Default)]
pub(crate) struct PanelState {
    pub(crate) leaving: bool,

    pub(crate) column: Option<Vec<ColumnDraw>>,

    pub(crate) monitor: Option<usize>,

    pub(crate) title: Option<Kind1RevealWindow>,

    pub(crate) status: Option<PaintLabel<'static>>,
}

pub(crate) fn help_text(process_assets: &ProcessAssets, key: Option<&str>) -> String {
    key.map(|key| process_assets.csf_text(key))
        .unwrap_or_default()
}

pub(crate) fn page_panel_state(
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    kind: ShellSlideKind,
    monitor: bool,
    status_key: impl FnOnce(&FrontendState) -> Option<String>,
    status_rect: RectPx,
) -> PanelState {
    use crate::app::frontend::shell_transition::shell_exit_wave;
    let exit = shell_exit_wave(&frontend.shell_exit, kind).map(|wave| wave.button_draws());
    if exit.is_some() {
        return PanelState {
            leaving: true,
            column: exit,
            ..PanelState::default()
        };
    }
    let column = frontend
        .shell_first_paint_slide
        .as_ref()
        .map(|wave| wave.button_draws());
    let monitor = if monitor {
        paint_shell_monitor(frontend)
    } else {
        None
    };
    let title = frontend.shell_page_title.paint(Instant::now());
    let text = help_text(process_assets, status_key(frontend).as_deref());
    let status = paint_shell_status_line(&mut frontend.shell_status_line, text, status_rect);
    PanelState {
        leaving: false,
        column,
        monitor,
        title,
        status,
    }
}

pub(crate) struct PanelStatics {
    gui: Gui,
    root: NodeId,
}

const PANEL_TITLE: i32 = 0x694;
const PANEL_STATUS: i32 = 0x695;

impl Default for PanelStatics {
    fn default() -> Self {
        let mut gui = Gui::new(4);
        let root = gui
            .create(NodeKind::Dialog, None)
            .expect("an empty tree takes its root");
        for id in [PANEL_TITLE, PANEL_STATUS] {
            let node = gui
                .create(NodeKind::Text, Some(root))
                .expect("the panel's tree holds both statics");
            let _ = gui.set(node, Prop::Id, Value::Int(id));
        }
        Self { gui, root }
    }
}

pub(crate) struct PanelStatic<'a> {
    pub(crate) text: std::borrow::Cow<'a, str>,
    pub(crate) rect: RectPx,
    pub(crate) align: ShellAlign,
    pub(crate) reveal: Option<crate::render::shell_text_reveal::PathAReveal>,
}

impl<'a> PanelStatic<'a> {
    pub(crate) fn title(
        text: impl Into<std::borrow::Cow<'a, str>>,
        rect: RectPx,
        align: ShellAlign,
        window: Kind1RevealWindow,
    ) -> Self {
        let reveal = Some(shell_reveal_path_a(window));
        let text = text.into();
        Self {
            text,
            rect,
            align,
            reveal,
        }
    }

    pub(crate) fn status(label: PaintLabel<'a>) -> Self {
        Self {
            text: label.text,
            rect: label.rect,
            align: label.align,
            reveal: label.path_a_reveal,
        }
    }
}

pub(crate) fn paint_panel_statics(
    ime: &ImeState,
    bit_font: &BitFont,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    statics: [Option<PanelStatic<'_>>; 2],
    scale: crate::ui::shell::geom::ShellScale,
) -> Vec<crate::render::shell_text::ShellTextDraw> {
    let mut panel = frontend.panel_statics.borrow_mut();
    let PanelStatics { gui, root } = &mut *panel;
    let root = *root;
    let mut reveals = [None; 2];
    for (index, shown) in statics.into_iter().enumerate() {
        let node = gui
            .tree()
            .children(root)
            .ok()
            .and_then(|c| c.get(index).copied());
        let Some(node) = node else { continue };
        let _ = gui.set(node, Prop::Visible, Value::Bool(shown.is_some()));
        let Some(shown) = shown else { continue };
        let _ = gui.set(node, Prop::Rect, Value::Rect(shown.rect));
        let _ = gui.set(node, Prop::Align, Value::Int(shown.align.0.into()));

        if !matches!(gui.get(node, Prop::Text), Ok(Some(Value::Text(old))) if *old == *shown.text) {
            let _ = gui.set(node, Prop::Text, Value::Text(shown.text.into_owned()));
        }
        reveals[index] = shown.reveal;
    }
    let reveal_of = |id: i32| match id {
        PANEL_TITLE => reveals[0],
        PANEL_STATUS => reveals[1],
        _ => None,
    };
    let style = GuiStyle {
        reveal_of: Some(&reveal_of),
        ..Default::default()
    };
    let mut paint = HudPaint::default();
    crate::app::frontend::skirmish_shell_render::gui_paint::paint_gui_into(
        &mut paint,
        ime,
        bit_font,
        frontend,
        match_state,
        process_assets,
        None,
        gui,
        root,
        scale,
        &[],
        style,
    );
    paint.texts
}

pub(crate) fn paint_shell_monitor(frontend: &mut FrontendState) -> Option<usize> {
    let frames = frontend
        .main_menu_shell_chrome
        .as_ref()
        .map_or(0, |chrome| chrome.warning_monitor_frames.len());
    let timers = !crate::app::frontend::shell_transition::shell_slide_running(frontend);
    frontend.shell_monitor.paint(Instant::now(), frames, timers)
}

pub(crate) fn paint_shell_status_line(
    shell_status_line: &mut PresentedKind1Static,
    text: String,
    window: RectPx,
) -> Option<PaintLabel<'static>> {
    let now = Instant::now();
    let status = shell_status_line;
    status.set_text(&text, now);
    let reveal = status.paint(now)?;
    (!text.is_empty()).then(|| PaintLabel {
        text: text.into(),
        rect: crate::ui::shell::layout::status_text_rect(window),
        align: ShellAlign::NONE,
        rgb: SHELL_TEXT_RGB_ENABLED,
        path_a_reveal: Some(shell_reveal_path_a(reveal)),
    })
}

pub(crate) fn active_page_title_text(
    frontend: &FrontendState,
    process_assets: &ProcessAssets,
    kind: crate::app::frontend::shell_transition::ShellSlideKind,
) -> String {
    use crate::app::frontend::shell_transition::ShellSlideKind;
    let key = match kind {
        ShellSlideKind::MoviesAndCredits => {
            crate::ui::movies_credits_shell::MOVIES_CREDITS_PAGE.title_key
        }
        ShellSlideKind::MovieList => crate::ui::movies_credits_shell::MOVIE_LIST_PAGE.title_key,
        ShellSlideKind::Mods => crate::ui::mods_shell::PAGE.title_key,
        ShellSlideKind::Campaign => crate::ui::campaign_shell::CAMPAIGN_PAGE.title_key,
        ShellSlideKind::LoadSavedGame => frontend.load_saved_game.as_ref().map_or(
            crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE.title_key,
            |browser| browser.game_title_label().0,
        ),
        ShellSlideKind::Keyboard => crate::ui::shell::keyboard::KEYBOARD_PAGE.title_key,
        ShellSlideKind::ChooseMap => crate::ui::skirmish_shell::CHOOSE_MAP_TITLE_KEY,
        ShellSlideKind::RandomMap => crate::ui::skirmish_shell::RANDOM_MAP_TITLE_KEY,

        ShellSlideKind::Options => {
            return frontend
                .options_dialog
                .as_ref()
                .map(|dialog| dialog.shell_title_text().to_owned())
                .unwrap_or_default();
        }

        ShellSlideKind::MainMenu | ShellSlideKind::Skirmish | ShellSlideKind::Score => {
            return String::new();
        }
    };
    process_assets.csf_text(key)
}

pub(crate) fn render_active_menu_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<MenuPageRenderResult> {
    match FamilyPage::menu_page(frontend) {
        Some(page) => render_menu_page(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            persistence,
            encoder,
            destination,
            page,
        ),
        None => Ok(MenuPageRenderResult::Fallback),
    }
}

pub(crate) fn render_menu_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    page: FamilyPage,
) -> Result<MenuPageRenderResult> {
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return Ok(MenuPageRenderResult::Fallback);
    };
    if page != FamilyPage::MoviesAndCredits {
        return Ok(MenuPageRenderResult::Fallback);
    }
    let wide = persistence.options_profile.wide_main_menu;
    page.tree(&renderer.gpu, frontend, wide);
    let layout = page.layout(&renderer.gpu, wide);
    super::movies_credits_render::render_headquarters_archive(
        art,
        renderer,
        frontend,
        process_assets,
        &layout,
        encoder,
        destination,
    );
    Ok(MenuPageRenderResult::Rendered)
}

pub(crate) fn family_art_ready(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) -> bool {
    frontend.main_menu_shell_chrome.is_some()
        && crate::app::App::ensure_skirmish_shell_chrome(
            renderer,
            frontend,
            process_assets,
            options_profile,
        )
}

pub(crate) struct FamilyFrame<'a> {
    pub(crate) label: &'static str,
    pub(crate) layout: &'a MenuPageLayout,
    pub(crate) panel: PanelState,

    pub(crate) title_key: &'static str,

    pub(crate) buttons: Option<(&'a Gui, NodeId)>,
    pub(crate) ids: Vec<u16>,
    pub(crate) style: GuiStyle<'a>,

    pub(crate) backdrop: bool,
    pub(crate) modern_chrome: bool,

    pub(crate) wide: Option<Vec<TexturedDraw<'a>>>,

    pub(crate) list_boxes: Vec<(RectPx, Option<RectPx>)>,

    pub(crate) under: Vec<TexturedDraw<'a>>,

    pub(crate) over_panel_art: Vec<TexturedDraw<'a>>,

    pub(crate) labels: Vec<PaintLabel<'a>>,

    pub(crate) over: HudPaint,

    pub(crate) cursor: bool,
}

impl<'a> FamilyFrame<'a> {
    pub(crate) fn new(
        label: &'static str,
        layout: &'a MenuPageLayout,
        panel: PanelState,
        title_key: &'static str,
    ) -> Self {
        Self {
            label,
            layout,
            panel,
            title_key,
            buttons: None,
            ids: layout.buttons.iter().map(|button| button.id).collect(),
            style: GuiStyle::default(),
            backdrop: false,
            modern_chrome: false,
            wide: None,
            list_boxes: Vec::new(),
            under: Vec::new(),
            over_panel_art: Vec::new(),
            labels: Vec::new(),
            over: HudPaint::default(),
            cursor: true,
        }
    }

    pub(crate) fn on(
        self,
        shell_controller: &'a DialogController,
        dialog: DialogResourceId,
        scratch: &'a Option<(Gui, NodeId)>,
    ) -> Self {
        let controller = shell_controller;
        let buttons = match scratch {
            Some((gui, root)) => Some((gui, *root)),
            None => controller
                .root_in(dialog)
                .map(|root| (controller.gui(), root)),
        };
        Self { buttons, ..self }
    }
}

pub(crate) fn encode_family_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: FamilyFrame<'_>,
) {
    let (Some(chrome), Some(atlas)) = (
        frontend.main_menu_shell_chrome.as_ref(),
        frontend.skirmish_shell_chrome.as_ref(),
    ) else {
        return;
    };
    let FamilyFrame {
        label,
        layout,
        panel,
        title_key,
        buttons,
        ids,
        style,
        backdrop,
        modern_chrome,
        wide,
        list_boxes,
        under,
        over_panel_art,
        labels,
        mut over,
        cursor,
    } = frame;
    let (screen, scale) = (layout.screen, layout.scale);
    let is_wide = wide.is_some();
    let mut draws = wide.unwrap_or_default();
    if backdrop {
        let placed = if is_wide { scale.centred() } else { scale };
        draws.push(TexturedDraw {
            texture: &chrome.texture,
            instances: shell_parent_background_instances(chrome, screen.w, screen.h, placed),
        });
        let mut backings = Vec::with_capacity(list_boxes.len());
        for (window, bar) in list_boxes {
            let size = (screen.w, screen.h);
            push_family_list_backing(&mut backings, chrome, size, scale, window, bar);
        }
        draws.push(TexturedDraw {
            texture: &chrome.texture,
            instances: backings,
        });
    }
    draws.extend(under);
    let mut panel_sprites = Vec::new();
    if !modern_chrome {
        panel_sprites = shell_paint::paint_chrome(
            chrome,
            layout.right_panel,
            (!is_wide).then_some(layout.lower_strip),
            screen.w,
        );
        if is_wide {
            panel_sprites.extend(shell_paint::paint_wide_lower_strip(
                chrome.lower_side_large_lwscrnl,
                layout.lower_strip,
                scale,
                shell_paint::CHROME_DEPTH,
            ));
        }
        panel_sprites.extend(panel.monitor.and_then(|frame| {
            shell_paint::paint_warning_monitor(chrome, layout.warning_monitor, frame, scale)
        }));
    }
    let mut widgets = match (&panel.column, buttons) {
        (Some(draws), _) => {
            if !modern_chrome {
                let column = shell_paint::paint_slide_column(chrome, layout.right_panel, draws);
                panel_sprites.extend(column);
            }
            HudPaint::default()
        }
        (None, Some((gui, root))) => {
            let style = GuiStyle {
                buttons: if modern_chrome {
                    ButtonArt::RasterCaption
                } else {
                    ButtonArt::Column
                },
                ..style
            };
            paint_gui_ids(
                &platform.ime,
                &renderer.bit_font,
                frontend,
                match_state,
                process_assets,
                gui,
                root,
                ids,
                scale,
                style,
            )
        }
        (None, None) => HudPaint::default(),
    };
    let title = panel.title.map(|window| {
        let rect = layout.right_panel.family_title_caption(layout.title);
        let text = process_assets.csf_text(title_key);
        PanelStatic::title(text, rect, ShellAlign::ART_CAPTION, window)
    });
    let mut text = shell_paint::paint_labels_scaled(&renderer.bit_font, &labels, scale.factor());
    let status = panel.status.map(PanelStatic::status);
    text.extend(paint_panel_statics(
        &platform.ime,
        &renderer.bit_font,
        frontend,
        match_state,
        process_assets,
        [title, status],
        scale,
    ));

    let joined = |first: &mut HudPaint, then: &mut HudPaint, material| -> Vec<SpriteInstance> {
        let mut lane = first.take_lane(material);
        if lane.is_empty() {
            return then.take_lane(material);
        }
        then.drain_lane(material, &mut lane);
        lane
    };
    let column = joined(&mut widgets, &mut over, Material::Column);
    let controls = joined(&mut widgets, &mut over, Material::Controls);
    text.append(&mut widgets.texts);
    text.append(&mut over.texts);
    draws.push(TexturedDraw {
        texture: &chrome.texture,
        instances: panel_sprites,
    });
    draws.extend(over_panel_art);
    draws.push(TexturedDraw {
        texture: &chrome.texture,
        instances: column,
    });
    draws.push(TexturedDraw {
        texture: &atlas.texture,
        instances: controls,
    });
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        label,
        ShellComposition {
            draws: &draws,
            text: &text,
            cursor: if cursor {
                software_cursor(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    persistence,
                    CURSOR_DEPTH,
                )
            } else {
                None
            },
            effects: None,
            smooth_art: false,
        },
    );
}
