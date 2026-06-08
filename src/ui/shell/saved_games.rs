use super::descriptor::DialogResourceId;
use super::geom::{self, RectPx};
use super::in_game_shell::{self, InGameShellLayout};
use super::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use crate::ui::skirmish_shell::{SavedSeedLayout, SavedSeedMode};

fn template(mode: SavedSeedMode, id: u16) -> RectPx {
    let (dialog, ..) = mode.template();
    super::layout_data::entry_of(dialog, id).map_or_else(RectPx::default, |entry| entry.rect)
}

const ACTION_DLU: RectPx = RectPx::new(425, 122, 108, 22);
const CONVERT_DLU_TOP: i32 = 152;

pub const fn saved_game_title_label(mode: SavedSeedMode) -> (&'static str, &'static str) {
    match mode {
        SavedSeedMode::Load => ("GUI:LoadMissionMenu", "Load Mission"),
        SavedSeedMode::Save => ("GUI:SaveMissionMenu", "Save Mission"),
        SavedSeedMode::Delete => ("GUI:DeleteMissionMenu", "Delete Mission"),
    }
}

fn ordinary_rect(dlu: RectPx, width: i32, height: i32) -> RectPx {
    in_game_shell::ordinary_child_rect(geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h), width, height)
}

pub fn saved_game_layout(
    mode: SavedSeedMode,
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
) -> SavedSeedLayout {
    let (_, list, _) = mode.template();
    let screen = RectPx::new(0, 0, width, height);
    let column_button = |top| {
        let action = ACTION_DLU;
        shell.button_rect(
            geom::dlu_rect(action.x, top, action.w, action.h),
            button_size,
        )
    };
    SavedSeedLayout {
        screen,
        dialog: screen,

        title: in_game_shell::right_panel_title_rect(width),
        prompt: ordinary_rect(template(mode, 0x40C), width, height),
        list: ordinary_rect(template(mode, list), width, height),
        name_edit: (mode == SavedSeedMode::Save)
            .then(|| ordinary_rect(template(mode, 0x526), width, height)),
        action: column_button(ACTION_DLU.y),
        convert: (mode == SavedSeedMode::Load).then(|| column_button(CONVERT_DLU_TOP)),
        load: None,
        delete: None,

        back: shell.lower_button_rect(width, button_size),

        blank: in_game_shell::status_line_rect(height),

        scale: crate::ui::shell::geom::RETAIL_SCALE,
    }
}

pub const LOAD_BUTTON: u16 = 0x040F;
pub const CONVERT_BUTTON: u16 = 0x7503;

pub const BACK_BUTTON: u16 = 0x0686;

pub const LOAD_LIST_HELP_KEY: &str = "STT:LoadList";

pub const LOAD_SAVED_GAME_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0x00B7),
    title_key: "GUI:LoadMissionMenu",
    stacked: &[
        MenuPageButtonSpec::new(LOAD_BUTTON, ACTION_DLU.y, "GUI:Load", "STT:LoadButtonLoad")
            .returning(LOAD_BUTTON as i32),
        MenuPageButtonSpec::new(
            CONVERT_BUTTON,
            CONVERT_DLU_TOP,
            "JIM:ConvertSave",
            "JIM:ConvertSaveHelp",
        ),
    ],
    back: MenuPageButtonSpec::new(BACK_BUTTON, 346, "GUI:Back", "STT:LoadButtonBack").returning(2),
};

#[derive(Debug, Clone)]
pub struct MainMenuSavedGameLayout {
    pub page: MenuPageLayout,

    pub list_window: RectPx,
    pub browser: SavedSeedLayout,
}

pub fn main_menu_saved_game_layout(
    mode: SavedSeedMode,
    width: u32,
    height: u32,
) -> MainMenuSavedGameLayout {
    let page = menu_page::compute_layout(&LOAD_SAVED_GAME_PAGE, width, height);
    saved_game_layout_on(mode, page, |_, rect| rect)
}

pub fn wide_main_menu_saved_game_layout(
    mode: SavedSeedMode,
    width: u32,
    height: u32,
) -> Option<MainMenuSavedGameLayout> {
    let page = menu_page::compute_wide_layout(&LOAD_SAVED_GAME_PAGE, width, height)?;
    Some(saved_game_layout_on(
        mode,
        page,
        MenuPageLayout::wide_content,
    ))
}

fn saved_game_layout_on(
    mode: SavedSeedMode,
    mut page: MenuPageLayout,
    placed: impl Fn(&MenuPageLayout, RectPx) -> RectPx,
) -> MainMenuSavedGameLayout {
    if mode != SavedSeedMode::Load {
        page.buttons.retain(|button| button.id != CONVERT_BUTTON);
    }
    let rect = |id| {
        let dlu = template(mode, id);
        geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h)
    };
    let list_window = rect(mode.template().1);
    let placed = |rect| placed(&page, rect);
    let button = |id| page.button_rect(id).expect("saved-game page button");
    let browser = SavedSeedLayout {
        screen: page.screen,
        dialog: page.screen,
        title: page.title,
        prompt: placed(rect(0x40C)),
        list: placed(RectPx::new(
            list_window.x,
            list_window.y,
            list_window.w + 1,
            list_window.h + 1,
        )),
        name_edit: (mode == SavedSeedMode::Save).then(|| placed(rect(0x526))),
        action: button(LOAD_BUTTON),
        convert: page.button_rect(CONVERT_BUTTON),
        load: None,
        delete: None,
        back: button(BACK_BUTTON),
        blank: page.status_help,
        scale: page.scale,
    };
    MainMenuSavedGameLayout {
        list_window: placed(list_window),
        page,
        browser,
    }
}

jimao_gui::scaled_rects!(MainMenuSavedGameLayout {
    page,
    list_window,
    browser
});

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn rect(values: &serde_json::Value) -> RectPx {
        let n = |i: usize| values[i].as_i64().unwrap() as i32;
        RectPx::new(n(0), n(1), n(2), n(3))
    }

    fn mode(id: u64) -> SavedSeedMode {
        match id {
            0xb7 => SavedSeedMode::Load,
            0x2b4 => SavedSeedMode::Save,
            0x2b5 => SavedSeedMode::Delete,
            _ => panic!("unexpected native resource"),
        }
    }

    #[test]
    fn main_menu_load_page_takes_the_family_rects() {
        let layout = main_menu_saved_game_layout(SavedSeedMode::Load, 800, 600);

        assert_eq!(layout.list_window, RectPx::new(119, 127, 399, 304));
        assert_eq!(layout.browser.list, RectPx::new(119, 127, 400, 305));
        assert_eq!(layout.browser.title, RectPx::new(635, 9, 163, 18));
        assert_eq!(layout.browser.blank, RectPx::new(10, 578, 456, 21));
        assert_eq!(layout.browser.action, RectPx::new(644, 199, 156, 42));
        assert_eq!(layout.browser.back, RectPx::new(644, 535, 156, 42));
        assert_eq!(layout.browser.name_edit, None);
        let save = main_menu_saved_game_layout(SavedSeedMode::Save, 800, 600);
        assert!(save.browser.list.y + save.browser.list.h <= save.browser.name_edit.unwrap().y);
        assert!(save.browser.list.h < layout.browser.list.h);
        assert_eq!(save.page.button_rect(CONVERT_BUTTON), None);
    }

    #[test]
    fn the_wide_page_centres_its_list_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            for mode in [
                SavedSeedMode::Load,
                SavedSeedMode::Save,
                SavedSeedMode::Delete,
            ] {
                let wide = wide_main_menu_saved_game_layout(mode, w, h).unwrap();
                let page = geom::fit_window(w, h, |w, h| main_menu_saved_game_layout(mode, w, h));
                let docked = menu_page::compute_wide_layout(&LOAD_SAVED_GAME_PAGE, w, h).unwrap();
                assert!(wide.page.is_wide(), "{w}x{h}");
                assert_eq!(wide.page.right_panel, docked.right_panel, "{w}x{h}");
                assert_eq!(wide.browser.scale, wide.page.scale, "{w}x{h}");
                assert_eq!(wide.browser.blank, wide.page.status_help, "{w}x{h}");
                assert_eq!(wide.browser.back, docked.button_rect(BACK_BUTTON).unwrap());
                assert_eq!(wide.browser.action, docked.button_rect(LOAD_BUTTON).unwrap());
                assert_eq!(wide.browser.convert, wide.page.button_rect(CONVERT_BUTTON));
                assert_eq!(wide.browser.convert.is_some(), mode == SavedSeedMode::Load);

                let step = wide.page.scale.factor().ceil() as i32 + 1;
                let mut parts = vec![
                    (wide.list_window, page.list_window),
                    (wide.browser.list, page.browser.list),
                ];
                parts.extend(wide.browser.name_edit.zip(page.browser.name_edit));
                assert_eq!(parts.len() == 3, mode == SavedSeedMode::Save);
                for (placed, centred) in parts {
                    assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                    assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                    assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                    assert!(placed.x + placed.w < wide.page.right_panel.top.x, "{w}x{h}");
                }
            }
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(wide_main_menu_saved_game_layout(SavedSeedMode::Load, w, h).is_none());
        }
    }
}
