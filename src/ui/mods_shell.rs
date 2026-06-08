use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use jimao_gui::shell::list::{ListMetrics, ROW_HEIGHT, ShellListGeometry, list_box_rect};
use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

pub(crate) const DIALOG: DialogResourceId = DialogResourceId(0x7E02);
pub(crate) const USE: u16 = 0x7E31;
pub(crate) const OPEN_FOLDER: u16 = 0x7E32;
pub(crate) const BACK: u16 = 0x7E33;
pub(crate) const CHECK: u16 = 0x7E34;
pub(crate) const NEW: u16 = 0x7E35;
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
pub(crate) const ADD: u16 = 0x7E36;

#[cfg(target_os = "android")]
pub(crate) const DELETE: u16 = 0x7E37;

#[cfg(target_os = "android")]
pub(crate) const PIN: u16 = 0x7E38;

#[cfg(target_os = "android")]
pub(crate) const RENAME: u16 = 0x7E39;

pub(crate) const TITLE_KEY: &str = "JIM:Mods";
pub(crate) const BUTTON_HELP_KEY: &str = "JIM:ModsHelp";

pub(crate) const PROMPT_KEY: &str = "JIM:ModsPrompt";

pub(crate) const LIST_ID: i32 = 0x1_0001;

pub(crate) const HINT_TEXT: u16 = 0x7E40;
pub(crate) const DETAIL_TEXTS: [u16; 5] = [0x7E41, 0x7E42, 0x7E43, 0x7E44, 0x7E45];
pub(crate) const PROMPT_TEXT: u16 = 0x7E46;

#[cfg(target_os = "android")]
pub(crate) const NAME_EDIT: u16 = 0x7E62;
#[cfg(target_os = "android")]
pub(crate) const NAME_OK: u16 = 0x7E63;
#[cfg(target_os = "android")]
pub(crate) const NAME_CLOSE: u16 = 0x7E64;

pub(crate) fn nodes() -> NodeSpec {
    let text = |id: u16, align: ShellAlign| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, Value::Int(align.0.into()))
    };
    let page = PAGE
        .nodes()
        .child(text(HINT_TEXT, ShellAlign::NONE))
        .children(DETAIL_TEXTS.map(|id| text(id, ShellAlign::NONE)))
        .child(text(PROMPT_TEXT, ShellAlign::H_CENTER).label(PROMPT_KEY));
    #[cfg(target_os = "android")]
    let page = page.children(name_dialog_nodes());
    page
}

#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NameDialogRects {

    pub(crate) panel: RectPx,

    pub(crate) body: RectPx,
    pub(crate) ok: RectPx,
    pub(crate) close: RectPx,
}

#[cfg(target_os = "android")]
impl NameDialogRects {

    pub(crate) fn new(
        dialog: RectPx,
        body: RectPx,
        ok: RectPx,
        close: RectPx,
        aspect: Option<f32>,
    ) -> Self {
        let h = aspect
            .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
            .map_or(dialog.h, |aspect| {
                ((dialog.w as f32 * aspect).round() as i32).max(80)
            });
        let y = dialog.y + (dialog.h - h) / 2;
        Self {
            panel: RectPx::new(dialog.x, y.max(0), dialog.w, h),
            body,
            ok,
            close,
        }
    }

    pub(crate) fn rect_of(&self, id: u16) -> Option<RectPx> {
        match id {
            NAME_OK => Some(self.ok),
            NAME_CLOSE => Some(self.close),
            _ => None,
        }
    }
}

#[cfg(target_os = "android")]
fn name_dialog_nodes() -> [NodeSpec; 3] {
    let hidden = |spec: NodeSpec| spec.with(Prop::Visible, Value::Bool(false));
    let button =
        |id: u16, key: &str| hidden(NodeSpec::new(NodeKind::Button).id(id.into()).label(key));
    [
        hidden(NodeSpec::new(NodeKind::Edit).id(NAME_EDIT.into())),
        button(NAME_OK, "TXT_OK"),
        button(NAME_CLOSE, "JIM:Close"),
    ]
}

#[cfg(target_os = "android")]
pub(crate) const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(USE, 122, "JIM:ModUse", "JIM:ModUseHelp"),
    MenuPageButtonSpec::new(CHECK, 149, "JIM:ModCheck", "JIM:ModCheckHelp"),
    MenuPageButtonSpec::new(NEW, 176, "JIM:ModNew", "JIM:ModNewHelp"),
    MenuPageButtonSpec::new(ADD, 203, "JIM:ModAdd", "JIM:ModAddHelp"),
    MenuPageButtonSpec::new(OPEN_FOLDER, 230, "JIM:ModExport", "JIM:ModExportHelp"),
    MenuPageButtonSpec::new(RENAME, 257, "JIM:ModRename", "JIM:ModRenameHelp"),
    MenuPageButtonSpec::new(DELETE, 284, "JIM:ModDelete", "JIM:ModDeleteHelp"),
    MenuPageButtonSpec::new(PIN, 311, "JIM:ModPin", "JIM:ModPinHelp"),
];

#[cfg(not(target_os = "android"))]
pub(crate) const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(USE, 122, "JIM:ModUse", "JIM:ModUseHelp"),
    MenuPageButtonSpec::new(CHECK, 149, "JIM:ModCheck", "JIM:ModCheckHelp"),
    MenuPageButtonSpec::new(NEW, 176, "JIM:ModNew", "JIM:ModNewHelp"),
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    MenuPageButtonSpec::new(ADD, 203, "JIM:ModAdd", "JIM:ModAddHelp"),
    MenuPageButtonSpec::new(
        OPEN_FOLDER,
        230,
        "JIM:ModsOpenFolder",
        "JIM:ModsOpenFolderHelp",
    ),
];

pub(crate) const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: TITLE_KEY,
    stacked: ACTIONS,
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModsLayout {
    pub(crate) page: MenuPageLayout,

    pub(crate) prompt: RectPx,
    pub(crate) list: RectPx,

    pub(crate) details: RectPx,

    pub(crate) name: RectPx,
    pub(crate) state: RectPx,
    pub(crate) author: RectPx,
    pub(crate) about: RectPx,
    pub(crate) terms: RectPx,
}

const LINE: i32 = ROW_HEIGHT;

const ROW_SLACK: i32 = 10;

pub(crate) fn compute_layout(screen_w: u32, screen_h: u32) -> ModsLayout {
    let page = menu_page::compute_layout(&PAGE, screen_w, screen_h);

    let width = page.right_panel.top.x;
    let height = page.lower_strip.y;
    let x = width / 10;
    let w = width - 2 * x;
    let prompt = RectPx::new(x, height / 10, w, LINE + 1);

    let rows = (height / 63).max(1);
    let list = RectPx::new(x, prompt.y + 26, w, rows * ROW_HEIGHT + ROW_SLACK);
    let details_y = list.y + list.h + 16;
    let details = RectPx::new(x, details_y, w, (height - 20 - details_y).max(0));

    let inset = 8;
    let text = |y: i32, h: i32| RectPx::new(x + inset, y, w - 2 * inset, h);
    let name = text(details.y + inset, LINE);
    let state = text(name.y + LINE, LINE);
    let author = text(state.y + LINE, LINE);
    let wrapped_y = author.y + LINE + 6;
    let wrapped_h = ((details.y + details.h - inset - wrapped_y - 6) / 2).max(0);
    let about = text(wrapped_y, wrapped_h);
    let terms = text(wrapped_y + wrapped_h + 6, wrapped_h);
    ModsLayout {
        page,
        prompt,
        list,
        details,
        name,
        state,
        author,
        about,
        terms,
    }
}

pub(crate) fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<ModsLayout> {
    let page = menu_page::compute_wide_layout(&PAGE, screen_w, screen_h)?;
    let authored = compute_layout(800, 600);
    let placed = |rect| page.wide_content(rect);
    Some(ModsLayout {
        prompt: placed(authored.prompt),
        list: placed(authored.list),
        details: placed(authored.details),
        name: placed(authored.name),
        state: placed(authored.state),
        author: placed(authored.author),
        about: placed(authored.about),
        terms: placed(authored.terms),
        page,
    })
}

jimao_gui::scaled_rects!(ModsLayout {
    page,
    prompt,
    list,
    details,
    name,
    state,
    author,
    about,
    terms
});

impl ModsLayout {

    pub(crate) fn rect_of(&self, id: u16) -> Option<RectPx> {
        if let Some(index) = DETAIL_TEXTS.iter().position(|text| *text == id) {
            return Some([self.name, self.state, self.author, self.about, self.terms][index]);
        }
        match id {
            PROMPT_TEXT => Some(self.prompt),
            HINT_TEXT => {
                let metrics = ListMetrics::scaled(self.page.scale);
                let list = ShellListGeometry::new(list_box_rect(self.list), 0, 0, metrics);
                let (content, top) = (list.content, list.row(2).y);
                Some(RectPx::new(
                    content.x + 8,
                    top,
                    content.w - 16,
                    (content.y + content.h - top).max(0),
                ))
            }
            _ => self.page.button_rect(id),
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::geom::fit_window;
    use jimao_gui::shell::list::{ListMetrics, list_box_geometry};

    #[test]
    fn the_list_and_the_details_fit_beside_the_panel_at_both_retail_sizes() {
        for (size, rows) in [((800, 600), 9), ((640, 480), 7)] {
            let layout = compute_layout(size.0, size.1);
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            {
                let add = layout.page.button_rect(ADD).unwrap();
                let new = layout.page.button_rect(NEW).unwrap();
                let back = layout.page.button_rect(BACK).unwrap();
                assert!(
                    add.y >= new.y + new.h && add.y + add.h <= back.y,
                    "{size:?}"
                );
            }
            let right = layout.page.right_panel.top.x;
            let bottom = layout.page.lower_strip.y;
            let mut above = 0;
            for rect in [layout.prompt, layout.list, layout.details] {
                assert!(rect.x > 0 && rect.x + rect.w < right, "{size:?} {rect:?}");
                assert!(
                    rect.y >= above && rect.y + rect.h < bottom,
                    "{size:?} {rect:?}"
                );
                above = rect.y + rect.h;
            }
            let mut line = layout.details.y;
            for rect in [
                layout.name,
                layout.state,
                layout.author,
                layout.about,
                layout.terms,
            ] {
                assert!(rect.y >= line && rect.h >= LINE, "{size:?} {rect:?}");
                line = rect.y + rect.h;
            }
            assert!(line < layout.details.y + layout.details.h);
            assert_eq!(
                list_box_geometry(layout.list, 30, 0, ListMetrics::RETAIL).visible_rows,
                rows
            );
        }
        assert_eq!(
            compute_layout(800, 600).page.button_rect(OPEN_FOLDER),
            Some(RectPx::new(644, 367, 156, 42))
        );
    }

    #[test]
    fn a_fitted_window_keeps_the_lists_rows() {
        for (width, height) in [(640, 480), (1280, 720), (1366, 768), (1920, 1080)] {
            let layout = fit_window(width, height, compute_layout);
            let metrics = ListMetrics::scaled(layout.page.scale);
            assert_eq!(
                list_box_geometry(layout.list, 30, 0, metrics).visible_rows,
                9,
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn the_wide_page_centres_its_boxes_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_layout(w, h).unwrap();
            let page = crate::ui::shell::geom::fit_window(w, h, compute_layout);
            assert!(wide.page.is_wide() && !page.page.is_wide(), "{w}x{h}");
            let step = wide.page.scale.factor().ceil() as i32 + 1;
            for (placed, centred) in [
                (wide.prompt, page.prompt),
                (wide.list, page.list),
                (wide.details, page.details),
                (wide.name, page.name),
                (wide.state, page.state),
                (wide.author, page.author),
                (wide.about, page.about),
                (wide.terms, page.terms),
            ] {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x + placed.w < wide.page.right_panel.top.x, "{w}x{h}");
            }
            assert_eq!(wide.rect_of(BACK), wide.page.button_rect(BACK), "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
    }
}
