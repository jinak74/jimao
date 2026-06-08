use crate::app::AppState;
use crate::ui::shell::geom::RectPx;

use super::super::headquarters_art::{ButtonTone, Scene, quad};
use super::super::headquarters_typography::{TextAlign, TextStyle};
use super::super::shell_pass::{TexturedDraw, encode_sprite_pass};
use super::{Action, Category, Language, Page, settings as preferences, title};

const WHITE: [f32; 3] = [0.91, 0.96, 0.92];
const MUTED: [f32; 3] = [0.67, 0.75, 0.71];
const INK: [f32; 3] = [0.04, 0.11, 0.09];
const TEAL: [f32; 3] = [0.47, 0.98, 0.83];
const WARNING: [f32; 3] = [1.0, 0.74, 0.49];
const DESIGN_SIZE: [f32; 2] = [1280.0, 800.0];

#[cfg(windows)]
pub(super) const ASSET_ROWS: usize = 5;

#[derive(Clone, Copy)]
struct Canvas {
    size: [i32; 2],
    scale: f32,
    offset: [f32; 2],
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        let size = [width.max(1) as f32, height.max(1) as f32];
        let scale = (size[0] / DESIGN_SIZE[0]).min(size[1] / DESIGN_SIZE[1]);
        Self {
            size: [size[0] as i32, size[1] as i32],
            scale,
            offset: [
                (size[0] - DESIGN_SIZE[0] * scale) / 2.0,
                (size[1] - DESIGN_SIZE[1] * scale) / 2.0,
            ],
        }
    }

    fn rect(self, [x, y, w, h]: [i32; 4]) -> RectPx {
        let left = self.offset[0] + x as f32 * self.scale;
        let top = self.offset[1] + y as f32 * self.scale;
        RectPx::new(
            left.round() as i32,
            top.round() as i32,
            (w as f32 * self.scale).round() as i32,
            (h as f32 * self.scale).round() as i32,
        )
    }

    fn window(self) -> RectPx {
        RectPx::new(0, 0, self.size[0], self.size[1])
    }
}

struct Button {
    bounds: RectPx,
    text: String,
    action: Action,
    tone: ButtonTone,
    enabled: bool,
    art_bounds: Option<RectPx>,
}

struct Label {
    bounds: RectPx,
    text: String,
    size: f32,
    color: [f32; 3],
    align: TextAlign,
}

pub(super) struct Projection {
    canvas: Canvas,
    scene: Scene,
    images: Vec<(Scene, RectPx)>,
    surfaces: Vec<(RectPx, f32)>,
    lines: Vec<(RectPx, [f32; 3], f32)>,
    text: Vec<Label>,
    paragraphs: Vec<Label>,
    buttons: Vec<Button>,
    default: Option<Action>,
}

impl Projection {
    fn new(canvas: Canvas, scene: Scene) -> Self {
        Self {
            canvas,
            scene,
            images: Vec::new(),
            surfaces: Vec::new(),
            lines: Vec::new(),
            text: Vec::new(),
            paragraphs: Vec::new(),
            buttons: Vec::new(),
            default: None,
        }
    }

    fn label(&mut self, bounds: [i32; 4], text: impl Into<String>, size: f32, color: [f32; 3]) {
        self.aligned_label(bounds, text, size, color, TextAlign::Left);
    }

    fn aligned_label(
        &mut self,
        bounds: [i32; 4],
        text: impl Into<String>,
        size: f32,
        color: [f32; 3],
        align: TextAlign,
    ) {
        self.text.push(Label {
            bounds: self.canvas.rect(bounds),
            text: text.into(),
            size: (size * self.canvas.scale).max(11.5),
            color,
            align,
        });
    }

    fn paragraph(&mut self, bounds: [i32; 4], text: impl Into<String>, size: f32, color: [f32; 3]) {
        self.paragraphs.push(Label {
            bounds: self.canvas.rect(bounds),
            text: text.into(),
            size: (size * self.canvas.scale).max(11.5),
            color,
            align: TextAlign::Left,
        });
    }

    fn panel(&mut self, bounds: [i32; 4], opacity: f32) {
        self.surfaces.push((self.canvas.rect(bounds), opacity));
    }

    fn rule(&mut self, bounds: [i32; 4], color: [f32; 3], opacity: f32) {
        self.lines.push((self.canvas.rect(bounds), color, opacity));
    }

    fn button(
        &mut self,
        bounds: [i32; 4],
        text: impl Into<String>,
        action: Action,
        primary: bool,
        enabled: bool,
    ) {
        self.buttons.push(Button {
            bounds: self.canvas.rect(bounds),
            text: text.into(),
            action,
            enabled,
            tone: if primary {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            art_bounds: None,
        });
    }

    fn card(
        &mut self,
        x: i32,
        photo: Scene,
        text: String,
        caption: &str,
        action: Action,
        enabled: bool,
    ) {
        let bounds = self.canvas.rect([x, 555, 352, 143]);
        self.images.push((photo, bounds));
        self.panel([x, 625, 352, 73], 0.96);
        self.rule([x, 555, 352, 1], TEAL, 0.48);
        self.label([x + 15, 650, 322, 30], caption, 15.0, MUTED);
        self.button([x, 692, 352, 48], text, action, false, enabled);
        if let Some(button) = self.buttons.last_mut() {
            button.art_bounds = Some(button.bounds);
            button.bounds = self.canvas.rect([x, 555, 352, 185]);
        }
    }

    pub(super) fn hit(&self, [x, y]: [f64; 2]) -> Option<Action> {
        self.buttons.iter().find_map(|button| {
            let r = button.bounds;
            (button.enabled
                && (r.x as f64..(r.x + r.w) as f64).contains(&x)
                && (r.y as f64..(r.y + r.h) as f64).contains(&y))
            .then_some(button.action)
        })
    }

    pub(super) fn default_action(&self) -> Option<Action> {
        self.default.filter(|action| self.enabled(*action))
    }

    pub(super) fn enabled(&self, action: Action) -> bool {
        self.buttons
            .iter()
            .any(|button| button.enabled && button.action == action)
    }

    pub(super) fn focus(&self, current: Option<Action>, reverse: bool) -> Option<Action> {
        let actions: Vec<_> = self
            .buttons
            .iter()
            .filter(|button| button.enabled)
            .map(|button| button.action)
            .collect();
        let count = actions.len();
        if count == 0 {
            return None;
        }
        let index = actions.iter().position(|action| Some(*action) == current);
        let next = match (index, reverse) {
            (Some(index), true) => (index + count - 1) % count,
            (Some(index), false) => (index + 1) % count,
            (None, true) => count - 1,
            (None, false) => 0,
        };
        actions.get(next).copied()
    }
}

pub(super) fn project(state: &AppState, page: Page) -> Projection {
    let gpu = &state.renderer.gpu;
    let canvas = Canvas::new(gpu.config.width, gpu.config.height);
    let scene = match page {
        Page::Assets | Page::StartupIssue => Scene::Setup,
        Page::Home | Page::Settings(_) | Page::Multiplayer | Page::Quit => Scene::Home,
    };
    let mut ui = Projection::new(canvas, scene);
    match page {
        Page::Home => home(&mut ui, state),
        Page::Settings(category) => settings(&mut ui, state, category),
        Page::Assets => assets(&mut ui, state),
        Page::StartupIssue => startup_issue(&mut ui, state),
        Page::Multiplayer => multiplayer(&mut ui),
        Page::Quit => quit(&mut ui),
    }
    header(&mut ui, page);
    if let Some(error) = &state.frontend.headquarters.settings_error {
        ui.panel([83, 745, 1114, 38], 1.0);
        ui.label([100, 754, 1080, 20], error, 15.0, WARNING);
    }
    ui
}

fn header(ui: &mut Projection, page: Page) {
    ui.surfaces.push((
        RectPx::new(0, 0, ui.canvas.size[0], ui.canvas.rect([0, 72, 0, 0]).y),
        0.97,
    ));
    ui.rule([0, 70, 1280, 1], TEAL, 0.47);
    ui.label([86, 21, 205, 34], "JIMAO", 26.0, TEAL);

    if page == Page::Home {
        #[cfg(any(feature = "wasm-net", not(all(target_arch = "wasm32", target_os = "unknown"))))]
        ui.button(
            [658, 16, 196, 40],
            title("Jol"),
            Action::Multiplayer,
            false,
            true,
        );
        ui.button(
            [865, 16, 110, 40],
            title("Settings"),
            Action::Settings,
            false,
            true,
        );
    } else if matches!(page, Page::Assets | Page::StartupIssue) {
        ui.button(
            [865, 16, 110, 40],
            title("Settings"),
            Action::Settings,
            false,
            true,
        );
    }
    if page == Page::Settings(Category::Language) {
        return;
    }
    let selected = crate::i18n::selected_language();
    ui.button(
        [991, 16, 94, 40],
        "조선어",
        Action::Change(preferences::Action::SetLanguage(Language::Korean)),
        selected.eq_ignore_ascii_case("ko"),
        true,
    );
    ui.button(
        [1096, 16, 101, 40],
        "English",
        Action::Change(preferences::Action::SetLanguage(Language::English)),
        selected.eq_ignore_ascii_case("en"),
        true,
    );
}

fn home(ui: &mut Projection, state: &AppState) {
    ui.label([83, 147, 726, 63], title("Title"), 47.0, WHITE);
    ui.label([87, 225, 575, 31], title("Subtitle"), 18.0, MUTED);
    ui.rule([87, 282, 62, 2], TEAL, 0.92);
    ui.button(
        [86, 318, 316, 63],
        title("Skirmish"),
        Action::Skirmish,
        true,
        true,
    );
    ui.button(
        [86, 394, 316, 58],
        title("Campaign"),
        Action::Campaign,
        false,
        true,
    );
    ui.button([86, 466, 130, 38], title("Quit"), Action::Quit, false, true);
    ui.default = Some(Action::Skirmish);
    if let Some((_, description)) = &state.frontend.headquarters.latest_save {
        let caption = if description.trim().is_empty() {
            title("ContinueHint")
        } else {
            description.clone()
        };
        ui.card(
            86,
            Scene::Frontline,
            title("Continue"),
            &caption,
            Action::Continue,
            true,
        );
    } else {
        ui.card(
            86,
            Scene::Frontline,
            title("Assets"),
            &title("AssetsCardHint"),
            Action::Category(Category::Assets),
            true,
        );
    }
    ui.card(
        462,
        Scene::Briefing,
        title("Saves"),
        &title("SavesHint"),
        Action::Saves,
        true,
    );
    ui.card(
        838,
        Scene::Training,
        title("Media"),
        &title("MediaHint"),
        Action::Movies,
        true,
    );
}

fn heading(ui: &mut Projection, title_text: String, hint: Option<String>) {
    ui.label([86, 115, 1080, 48], title_text, 39.0, WHITE);
    if let Some(hint) = hint {
        ui.label([88, 170, 1080, 25], hint, 18.0, MUTED);
    }
    ui.rule([87, 210, 65, 2], TEAL, 0.9);
}

fn settings(ui: &mut Projection, state: &AppState, category: Category) {
    ui.panel([0, 72, 1280, 728], 0.58);
    heading(ui, title("Settings"), None);
    ui.panel([86, 229, 239, 456], 0.94);
    ui.panel([339, 229, 851, 456], 0.96);
    ui.rule([86, 229, 239, 2], TEAL, 0.55);
    ui.rule([339, 229, 851, 2], TEAL, 0.55);
    for (index, tab) in Category::ALL.into_iter().enumerate() {
        ui.button(
            [104, 251 + index as i32 * 67, 203, 50],
            tab.label(),
            Action::Category(tab),
            tab == category,
            true,
        );
    }
    ui.button([104, 612, 203, 49], title("Back"), Action::Back, false, true);
    ui.label([363, 250, 489, 36], category.label(), 26.0, WHITE);
    ui.aligned_label(
        [901, 258, 265, 24],
        crate::app::BUILD_STAMP,
        14.0,
        MUTED,
        TextAlign::Right,
    );
    ui.rule([362, 296, 804, 1], TEAL, 0.37);

    let ready =
        state.process_assets.manager().is_some() && state.frontend.main_menu_shell_error.is_none();
    let rows = preferences::rows(
        category,
        &state.platform,
        &state.persistence.options_profile,
        ready,
    );
    for (index, row) in rows.into_iter().enumerate() {
        let y = 307 + (index as i32) * 68;
        let stepping = row.controls.first().is_some_and(|control| {
            matches!(
                control.action,
                preferences::Action::ChangeDisplay(_) | preferences::Action::ChangeVolume(_, _)
            )
        });
        if index % 2 == 0 {
            ui.rule([362, y, 804, 60], [0.13, 0.22, 0.20], 0.28);
        }
        let label_height = if stepping || row.value.is_none() { 53 } else { 25 };
        ui.label([375, y + 3, 420, label_height], row.label, 19.0, WHITE);
        if let Some(value) = row.value {
            if stepping {
                ui.aligned_label([849, y + 3, 234, 52], value, 18.0, WHITE, TextAlign::Center);
            } else {
                ui.label([375, y + 30, 522, 27], value, 16.0, MUTED);
            }
        }
        let width = match (stepping, row.controls.len()) {
            (true, _) => 53,
            (false, 1) => 217,
            (false, _) => 132,
        };
        let left = 1154 - (width + 9) * row.controls.len() as i32 + 9;
        for (index, control) in row.controls.into_iter().enumerate() {
            let x = if stepping {
                if index == 0 { 790 } else { 1101 }
            } else {
                left + (width + 9) * index as i32
            };
            ui.button(
                [x, y + 5, width, 47],
                control.label,
                Action::Change(control.action),
                control.selected,
                control.enabled,
            );
        }
        ui.rule([362, y + 60, 804, 1], MUTED, 0.22);
    }
    if category == Category::Assets && cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        ui.paragraph(
            [375, 384, 763, 65],
            crate::i18n::tr("JIM:HeadquartersSettingsBrowserFolder"),
            17.0,
            MUTED,
        );
    }
}

#[cfg(windows)]
pub(super) fn asset_item_count(state: &AppState) -> usize {
    use crate::app::game_data_setup::GameFolderStatus;
    let setup = &state.frontend.game_data_setup;
    let candidates = setup.candidates();
    if let Some(candidate) = state
        .frontend
        .headquarters
        .issue_candidate
        .and_then(|at| candidates.get(at))
        && let GameFolderStatus::Invalid(issues) = &candidate.status
    {
        issues.len()
    } else if let Some((_, issues)) = setup
        .inspection_report()
        .filter(|(_, issues)| !issues.is_empty())
    {
        issues.len()
    } else {
        candidates.len()
    }
}

#[cfg(windows)]
fn assets(ui: &mut Projection, state: &AppState) {
    use crate::app::game_data_setup::GameFolderStatus;

    let setup = &state.frontend.game_data_setup;
    let candidates = setup.candidates();
    let hq = &state.frontend.headquarters;
    let detail = hq
        .issue_candidate
        .and_then(|at| candidates.get(at))
        .and_then(|candidate| match &candidate.status {
            GameFolderStatus::Ready => None,
            GameFolderStatus::Invalid(issues) => {
                Some((candidate.path.as_path(), issues.as_slice()))
            }
        });
    let report = setup
        .inspection_report()
        .filter(|(_, issues)| !issues.is_empty());
    let shown_issue = detail.or(report);
    let showing_issues = shown_issue.is_some();
    let middle = asset_item_count(state);
    let offset = hq.asset_offset.min(middle.saturating_sub(ASSET_ROWS));
    let search_error = setup.error().or(setup.scan_error());
    let status = if let Some(error) = search_error {
        error.to_owned()
    } else if setup.is_validating() {
        title("Validating")
    } else if setup.is_scanning() {
        title("Scanning")
    } else if showing_issues {
        title("Required")
    } else if setup.scan_cancelled() {
        title("Cancelled")
    } else if !setup.has_scanned() {
        title("Preparing")
    } else if candidates
        .iter()
        .any(|candidate| matches!(candidate.status, GameFolderStatus::Ready))
    {
        title("ChooseCandidate")
    } else {
        title("NoCandidate")
    };

    ui.panel([0, 72, 1280, 728], 0.26);
    heading(ui, title("Assets"), Some(title("AssetsHint")));
    ui.panel([86, 241, 900, 406], 0.96);
    ui.rule([86, 241, 900, 1], TEAL, 0.55);
    ui.label(
        [105, 260, 862, 32],
        status,
        19.0,
        if showing_issues || search_error.is_some() {
            WARNING
        } else {
            WHITE
        },
    );
    let configured = state
        .platform
        .game_config
        .as_ref()
        .filter(|_| state.frontend.main_menu_shell_error.is_none())
        .map(|config| config.paths.ra2_dir.as_path());
    if let Some((folder, issues)) = shown_issue {
        ui.label(
            [105, 306, 862, 23],
            folder.display().to_string(),
            15.0,
            MUTED,
        );
        for (index, issue) in issues.iter().skip(offset).take(ASSET_ROWS).enumerate() {
            let y = 343 + index as i32 * 51;
            ui.label([105, y, 862, 34], issue, 16.0, WHITE);
            ui.rule([105, y + 33, 862, 1], MUTED, 0.25);
        }
    } else {
        if let Some(folder) = configured {
            ui.label(
                [105, 302, 862, 23],
                crate::i18n::tr_fill("JIM:HqCurrentFolder", &[("folder", &folder.display())]),
                15.0,
                MUTED,
            );
        }
        for (index, candidate) in candidates.iter().enumerate().skip(offset).take(ASSET_ROWS) {
            let y = 327 + (index - offset) as i32 * 51;
            let ready = matches!(candidate.status, GameFolderStatus::Ready);
            ui.label(
                [106, y + 6, 632, 28],
                candidate.path.display().to_string(),
                16.0,
                if ready { WHITE } else { MUTED },
            );
            let (label, action) = if ready {
                (title("UseFolder"), Action::Select(index))
            } else {
                (title("Details"), Action::Inspect(index))
            };
            ui.button([748, y, 210, 39], label, action, ready, setup.can_choose());
            ui.rule([104, y + 45, 862, 1], MUTED, 0.28);
        }
    }
    if middle > ASSET_ROWS {
        ui.button(
            [765, 594, 91, 35],
            title("Previous"),
            Action::AssetPage(-1),
            false,
            offset > 0,
        );
        ui.button(
            [864, 594, 94, 35],
            title("Next"),
            Action::AssetPage(1),
            false,
            offset + ASSET_ROWS < middle,
        );
    }
    ui.button(
        [86, 676, 244, 51],
        title("Browse"),
        Action::Browse,
        true,
        setup.can_choose(),
    );
    let (label, action) = if setup.is_scanning() {
        (title("CancelSearch"), Action::CancelScan)
    } else {
        (title("Search"), Action::Scan)
    };
    ui.button(
        [344, 676, 225, 51],
        label,
        action,
        false,
        setup.can_choose(),
    );
    let back = if showing_issues || setup.show_panel() || hq.page == Page::Assets {
        "Back"
    } else {
        "Quit"
    };
    ui.button(
        [583, 676, 132, 51],
        title(back),
        if back == "Quit" {
            Action::Quit
        } else {
            Action::Back
        },
        false,
        true,
    );
}

#[cfg(target_os = "android")]
fn assets(ui: &mut Projection, state: &AppState) {
    game_files_panel(ui, state, true);
}

#[cfg(not(any(windows, target_os = "android")))]
fn assets(_: &mut Projection, _: &AppState) {}

fn startup_issue(ui: &mut Projection, state: &AppState) {
    game_files_panel(ui, state, false);
}

fn game_files_panel(ui: &mut Projection, state: &AppState, management: bool) {
    use crate::i18n::{tr, tr_fill};
    use crate::ui::asset_import::{AVAILABLE, ImportStep};

    let import = &state.frontend.asset_import;
    let config = state
        .platform
        .game_config
        .as_ref()
        .map(|config| config.paths.ra2_dir.display().to_string());
    let setup = state.process_assets.manager().is_none();
    let heading_text = if import.is_open() {
        import.title()
    } else if management {
        title("Assets")
    } else if setup {
        tr("JIM:GameFilesNotFound")
    } else {
        tr("JIM:StartupRejected")
    };
    heading(ui, heading_text, None);
    ui.panel([86, 241, 900, 406], 0.96);
    ui.rule([86, 241, 900, 1], TEAL, 0.55);
    let details = if import.is_open() {
        let config_file = crate::util::config::GameConfig::path();
        let config_file = config_file.as_ref().map(|path| path.display().to_string());
        import.body(
            config.as_deref().unwrap_or(""),
            config_file.as_deref().unwrap_or(""),
        )
    } else if management {
        config.map_or_else(
            || tr("JIM:HqAssetsHint"),
            |path| tr_fill("JIM:HqCurrentFolder", &[("folder", &path)]),
        )
    } else {
        let error = state
            .frontend
            .main_menu_shell_error
            .as_deref()
            .unwrap_or_default();
        tr_fill("JIM:StartupDetails", &[("details", &error)])
    };
    ui.paragraph([108, 266, 850, 362], details, 18.0, WHITE);
    let (key, action) = match import.step() {
        ImportStep::Closed if AVAILABLE && (setup || management) => {
            ("JIM:ImportGameFiles", Action::Import)
        }
        ImportStep::ChooseFolder | ImportStep::Failed(_) => {
            ("JIM:ChooseFolder", Action::ChooseImport)
        }
        ImportStep::Copying { .. } => ("JIM:Cancel", Action::CancelImport),
        ImportStep::Done => ("JIM:HqContinue", Action::CloseImport),
        _ => ("JIM:Quit", Action::Quit),
    };
    ui.button(
        [86, 676, 244, 51],
        tr(key),
        action,
        true,
        import.step() != &ImportStep::Cancelling,
    );
    if matches!(
        import.step(),
        ImportStep::ChooseFolder | ImportStep::Failed(_)
    ) {
        ui.button(
            [344, 676, 180, 51],
            tr("JIM:Cancel"),
            Action::CancelImport,
            false,
            true,
        );
    }
    if management && !import.is_open() {
        ui.button([344, 676, 180, 51], title("Back"), Action::Back, false, true);
    }
}

fn multiplayer(ui: &mut Projection) {
    ui.panel([0, 72, 1280, 728], 0.58);
    heading(ui, title("Jol"), None);
    let web = cfg!(all(target_arch = "wasm32", target_os = "unknown"));
    let online_hint = if web { "JolOnlineBrowserHint" } else { "JolOnlineHint" };
    let lan_hint = if web { "JolLanBrowserHint" } else { "JolLanHint" };
    let choices = [
        (86, Scene::Briefing, "JolOnline", online_hint, Action::Jol),
        (651, Scene::Frontline, "JolLan", lan_hint, Action::Lan),
    ];
    for (x, photo, caption, description, action) in choices {
        ui.images.push((photo, ui.canvas.rect([x, 237, 539, 202])));
        ui.panel([x, 425, 539, 151], 0.97);
        ui.rule([x, 237, 539, 2], TEAL, 0.67);
        ui.paragraph([x + 18, 445, 503, 49], title(description), 18.0, WHITE);
        ui.button([x + 18, 506, 503, 54], title(caption), action, true, true);
    }
    ui.button([86, 615, 165, 50], title("Back"), Action::Back, false, true);
}

fn quit(ui: &mut Projection) {
    ui.panel([0, 72, 1280, 728], 0.72);
    ui.panel([360, 255, 560, 259], 0.99);
    ui.rule([360, 255, 560, 1], TEAL, 0.7);
    ui.label([394, 302, 492, 45], title("QuitPrompt"), 32.0, WHITE);
    ui.button(
        [394, 420, 235, 52],
        title("Back"),
        Action::Back,
        false,
        true,
    );
    ui.button([643, 420, 241, 52], title("Quit"), Action::Exit, true, true);
}

pub(super) fn draw(
    state: &mut AppState,
    ui: &Projection,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) {
    let renderer = &state.renderer;
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return;
    };

    let mut draws = vec![art.backdrop(ui.scene, ui.canvas.window(), 1.0, 0.99)];
    let surface = |(area, alpha)| art.panel(area, alpha, 0.59);
    draws.extend(
        ui.images
            .iter()
            .map(|&(scene, area)| art.backdrop(scene, area, 1.0, 0.72)),
    );
    draws.extend(ui.surfaces.iter().copied().map(surface));
    let mut lines = Vec::new();
    for &(area, color, alpha) in &ui.lines {
        lines.push(quad(area, 0.42, color, alpha));
    }
    let mut labels = Vec::new();
    for label in &ui.text {
        labels.extend(art.font.line(
            &label.text,
            label.bounds,
            TextStyle {
                pixels: label.size,
                bold: label.size >= 22.0 * ui.canvas.scale,
                align: label.align,
                color: label.color,
                depth: 0.10,
            },
        ));
    }
    for paragraph in &ui.paragraphs {
        labels.extend(art.font.paragraph(
            &paragraph.text,
            paragraph.bounds,
            TextStyle {
                pixels: paragraph.size,
                bold: false,
                align: paragraph.align,
                color: paragraph.color,
                depth: 0.10,
            },
        ));
    }
    let hq = &state.frontend.headquarters;
    let hovered = hq.pointer.and_then(|point| ui.hit(point));
    let mut buttons = Vec::new();
    for button in &ui.buttons {
        let bounds = button.art_bounds.unwrap_or(button.bounds);
        let hot =
            (hovered == Some(button.action) || hq.focus == Some(button.action)) && button.enabled;
        let pressed = hovered == Some(button.action) && hq.pressed == Some(button.action);
        let tint = if !button.enabled {
            [0.67, 0.73, 0.70]
        } else if pressed {
            [0.8; 3]
        } else if hot {
            [1.22; 3]
        } else {
            [1.0; 3]
        };
        if hot {
            let r = button.bounds;
            let edge = ((ui.canvas.scale * 1.5) as i32).max(1);
            for xywh in [
                [r.x, r.y, r.w, edge],
                [r.x, r.y + r.h - edge, r.w, edge],
                [r.x, r.y, edge, r.h],
                [r.x + r.w - edge, r.y, edge, r.h],
            ] {
                lines.push(quad(
                    RectPx::new(xywh[0], xywh[1], xywh[2], xywh[3]),
                    0.28,
                    TEAL,
                    0.9,
                ));
            }
        }
        buttons.push((
            bounds,
            button.tone,
            tint,
            if button.enabled { 1.0 } else { 0.57 },
        ));
        let pixels = if bounds.h >= (55.0 * ui.canvas.scale) as i32 {
            22.0
        } else {
            16.0
        };
        let inset = (9.0 * ui.canvas.scale).round().max(4.0) as i32;
        labels.extend(art.font.line(
            &button.text,
            RectPx::new(
                bounds.x + inset,
                bounds.y,
                (bounds.w - 2 * inset).max(0),
                bounds.h,
            ),
            TextStyle {
                pixels: (pixels * ui.canvas.scale).max(11.5),
                bold: true,
                align: TextAlign::Center,
                color: match (button.enabled, button.tone) {
                    (true, ButtonTone::Primary) => INK,
                    (true, ButtonTone::Secondary) => WHITE,
                    (false, _) => MUTED,
                },
                depth: 0.10,
            },
        ));
    }
    draws.push(art.buttons(buttons, 0.32));
    draws.push(TexturedDraw {
        texture: &art.fill,
        instances: lines,
    });
    draws.push(TexturedDraw {
        texture: art.font.atlas(),
        instances: labels,
    });
    encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (view, &renderer.depth_view),
        "Command headquarters",
        &draws,
    );
}
