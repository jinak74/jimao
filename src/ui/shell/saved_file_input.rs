use crate::ui::shell::page::{self, PageCue, PageEvent};
use crate::ui::skirmish_shell::saved_seed_browser::{
    ACTION, BACK, BROWSER_DIALOG, CONVERT, DELETE, EDIT, LIST, LOAD, NO, PROMPT, PROMPT_DIALOG,
    TITLE, YES,
};
use crate::ui::skirmish_shell::{
    SavedSeedBrowserState, SavedSeedLayout, SavedSeedMode, SavedSeedOutcome,
};
use jimao_gui::{InputEvent, Key, MouseButton, Prop, Value};
use winit::keyboard::KeyCode;

pub enum BrowserInputResult<I> {
    Outcome(SavedSeedOutcome<I>),
    PromptAnswer(bool),

    Cue(PageCue),
}

fn sync<I: Clone + PartialEq>(
    browser: &mut SavedSeedBrowserState<I>,
    layout: &SavedSeedLayout,
    extent: (u32, u32),
) {

    let enabled = [
        (ACTION, browser.action_enabled()),
        (CONVERT, browser.convert_enabled()),
        (LOAD, browser.selected_saved().is_some()),
        (DELETE, browser.selected_saved().is_some()),
    ];

    let prompt = browser.prompt.as_ref().map(|prompt| {
        let shell_box = prompt.shell_box();
        let retail = crate::ui::shell::geom::RETAIL_SCALE;
        let parts = shell_box.parts(extent.0 as i32, extent.1 as i32, retail);
        (shell_box, parts)
    });
    let rows = Value::Int(browser.entries.len() as i32);
    let statics = browser.statics;
    let ui = &mut browser.ui;
    ui.set_scale_in(BROWSER_DIALOG, layout.scale);
    ui.set_prop(BROWSER_DIALOG, LIST, Prop::RowCount, rows);
    for (id, on) in enabled {
        ui.set_prop(BROWSER_DIALOG, id, Prop::Enabled, Value::Bool(on));
    }
    if let Some(root) = ui.root_in(BROWSER_DIALOG) {
        page::sync_rects(ui.gui_mut(), root, |id| match id {
            LIST => Some(layout.list),
            EDIT => layout.name_edit,
            ACTION => Some(layout.action),
            CONVERT => layout.convert,
            LOAD => layout.load,
            DELETE => layout.delete,
            BACK => Some(layout.back),
            TITLE => statics.then_some(layout.title),
            PROMPT => statics.then_some(layout.prompt),
            _ => None,
        });
    }
    if let (Some((shell_box, parts)), Some(root)) = (prompt.as_ref(), ui.root_in(PROMPT_DIALOG)) {
        let gui = ui.gui_mut();
        page::sync_rects(gui, root, |id| match id {
            YES | NO => parts.rect_of(id),
            _ => None,
        });
        shell_box.sync(gui, root, parts);
    }
}

fn take_events<I: Clone + PartialEq>(
    browser: &mut SavedSeedBrowserState<I>,
    setups: bool,
) -> Vec<BrowserInputResult<I>> {
    let events = browser.ui.drain_events();
    let events = page::page_events(browser.ui.gui(), events);
    let mut out = Vec::with_capacity(events.len());
    for event in events {
        let result = match event {
            PageEvent::Cue(cue) => Some(BrowserInputResult::Cue(cue)),
            PageEvent::Activated(id @ (YES | NO)) if browser.prompt.is_some() => {
                Some(BrowserInputResult::PromptAnswer(id == YES))
            }
            PageEvent::Selected(LIST, row) => {
                browser.select(row as usize);
                None
            }

            PageEvent::DoubleClicked(LIST, _)
                if browser.mode == SavedSeedMode::Load && browser.action_enabled() =>
            {
                browser
                    .selected_saved()
                    .cloned()
                    .map(SavedSeedOutcome::Load)
                    .map(BrowserInputResult::Outcome)
            }
            PageEvent::DoubleClicked(LIST, _) if setups => {
                browser.setup_outcome(LOAD).map(BrowserInputResult::Outcome)
            }
            PageEvent::Activated(ACTION) => {
                browser.action_outcome().map(BrowserInputResult::Outcome)
            }
            PageEvent::Activated(CONVERT) if browser.convert_enabled() => browser
                .selected_saved()
                .cloned()
                .map(SavedSeedOutcome::BeginConvert)
                .map(BrowserInputResult::Outcome),
            PageEvent::Submitted(EDIT, _) if browser.mode == SavedSeedMode::Save => {
                browser.action_outcome().map(BrowserInputResult::Outcome)
            }
            PageEvent::Activated(BACK) => {
                Some(BrowserInputResult::Outcome(SavedSeedOutcome::Close))
            }
            PageEvent::Activated(id @ (LOAD | DELETE)) => {
                browser.setup_outcome(id).map(BrowserInputResult::Outcome)
            }
            _ => None,
        };
        out.extend(result);
    }
    out
}

pub fn pointer<I: Clone + PartialEq>(
    browser: &mut SavedSeedBrowserState<I>,
    layout: &SavedSeedLayout,
    extent: (u32, u32),
    (x, y): (i32, i32),
    down: Option<bool>,
) -> Vec<BrowserInputResult<I>> {
    sync(browser, layout, extent);
    browser.ui.on_input(InputEvent::PointerMove { x, y });
    let button = MouseButton::Left;
    match down {
        Some(true) => {
            if browser.prompt.is_none() && browser.ui.gui().hovered() != browser.node(EDIT) {
                browser.ui.focus_control(BROWSER_DIALOG, None);
            }
            browser
                .ui
                .on_input(InputEvent::PointerDown { x, y, button });
        }
        Some(false) => {
            browser.ui.on_input(InputEvent::PointerUp { x, y, button });
        }
        None => {}
    }
    take_events(browser, layout.load.is_some())
}

pub fn key<I: Clone + PartialEq>(
    browser: &mut SavedSeedBrowserState<I>,
    code: Option<KeyCode>,
    text: Option<&str>,
) -> Vec<BrowserInputResult<I>> {

    if browser.is_naming_conversion() && browser.prompt.is_none() && code == Some(KeyCode::Escape) {
        return vec![BrowserInputResult::Outcome(SavedSeedOutcome::Close)];
    }
    let event = super::controller::gui_input(code, false, text);
    let Some(event) = event.filter(|e| !matches!(e, InputEvent::Key(Key::Tab | Key::BackTab)))
    else {
        return Vec::new();
    };
    browser.ui.on_input(event);
    take_events(browser, false)
}

pub fn update<I: Clone + PartialEq>(
    browser: &mut SavedSeedBrowserState<I>,
    layout: &SavedSeedLayout,
    extent: (u32, u32),
    measure: impl Fn(&str) -> u32,
) {
    sync(browser, layout, extent);
    browser.ui.poll();
    browser.ui.drain_events();
    if let (Some(_), Some(node)) = (layout.name_edit, browser.node(EDIT)) {
        let _ = browser.ui.gui_mut().keep_caret_in_view(node, &measure);
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::skirmish_shell::{SavedSeedBrowserRow, SavedSeedPrompt, SavedSeedPromptPurpose};
    use std::path::PathBuf;
    use jimao_gui::shell::list::{ListMetrics, ShellListGeometry};

    fn fixture(
        mode: SavedSeedMode,
        count: usize,
    ) -> (SavedSeedBrowserState<PathBuf>, SavedSeedLayout) {
        let layout = crate::ui::skirmish_shell::compute_saved_seed_layout(mode, 800, 600);
        let rows = (0..count)
            .map(|i| SavedSeedBrowserRow {
                file_name: Some(PathBuf::from(format!("save{i}.bin"))),
                description: format!("Save {i}").into(),
                last_write_time: (count - i) as u64,
                visible: true,
                loadable: true,
                migratable: false,
            })
            .collect();
        let visible =
            ShellListGeometry::new(layout.list, count, 0, ListMetrics::scaled(layout.scale))
                .visible_rows;
        let browser = SavedSeedBrowserState::open_rows(
            mode,
            rows,
            "Working".into(),
            "New".into(),
            100,
            visible,
        );
        (browser, layout)
    }

    fn click<I: Clone + PartialEq>(
        browser: &mut SavedSeedBrowserState<I>,
        layout: &SavedSeedLayout,
        at: (i32, i32),
    ) -> Vec<BrowserInputResult<I>> {
        let mut out = pointer(browser, layout, (800, 600), at, Some(true));
        out.extend(pointer(browser, layout, (800, 600), at, Some(false)));
        out
    }

    fn error() -> SavedSeedPrompt<PathBuf> {
        SavedSeedPrompt {
            purpose: SavedSeedPromptPurpose::Error,
            body: "Failure".into(),
            affirmative: "OK".into(),
            negative: None,
        }
    }

    #[test]
    fn prompt_blocks_editor_and_base_escape_does_not_close_browser() {
        let (mut browser, _) = fixture(SavedSeedMode::Save, 0);
        let before = browser.description();
        assert!(key(&mut browser, Some(KeyCode::Escape), Some("\u{1b}")).is_empty());
        assert_eq!(browser.description(), before);
        browser.show_prompt(error());
        assert!(key(&mut browser, None, Some("typed")).is_empty());
        assert_eq!(browser.description(), before);
        assert!(matches!(
            key(&mut browser, Some(KeyCode::Enter), None)[..],
            [BrowserInputResult::PromptAnswer(false)]
        ));
        assert!(browser.prompt.is_some(), "the app owns prompt resolution");
    }

    #[test]
    fn a_press_on_a_prompt_button_cues_and_its_release_answers() {
        let (mut browser, layout) = fixture(SavedSeedMode::Save, 0);
        let parts = error()
            .shell_box()
            .parts(800, 600, crate::ui::shell::geom::RETAIL_SCALE);
        let (dialog, ok) = (parts.dialog, parts.button(0));
        browser.show_prompt(error());
        assert!(click(&mut browser, &layout, (dialog.x + 2, dialog.y + 2)).is_empty());
        assert!(matches!(
            click(&mut browser, &layout, (ok.x + 2, ok.y + 2))[..],
            [
                BrowserInputResult::Cue(PageCue::Button),
                BrowserInputResult::PromptAnswer(true)
            ]
        ));
    }

    #[test]
    fn double_click_loads_the_selection_even_below_the_rows() {
        let (mut browser, layout) = fixture(SavedSeedMode::Load, 2);
        let geometry = ShellListGeometry::new(layout.list, 2, 0, ListMetrics::scaled(layout.scale));
        let row = geometry.row(1);
        assert!(matches!(
            click(&mut browser, &layout, (row.x + 2, row.y + 2))[..],
            [BrowserInputResult::Cue(PageCue::ListClick)]
        ));
        assert!(matches!(
            &click(&mut browser, &layout, (row.x + 2, row.y + 2))[..],
            [BrowserInputResult::Outcome(SavedSeedOutcome::Load(path))] if *path == *"save1.bin"
        ));
        let below = geometry.row(geometry.visible_rows - 1);
        browser.reset_interaction();
        assert!(click(&mut browser, &layout, (below.x + 2, below.y + 2)).is_empty());
        assert!(matches!(
            &click(&mut browser, &layout, (below.x + 2, below.y + 2))[..],
            [BrowserInputResult::Outcome(SavedSeedOutcome::Load(path))] if *path == *"save1.bin"
        ));
        assert_eq!(browser.selected(), Some(1));
    }

    #[test]
    fn load_and_double_click_keep_their_action_on_convertible_rows() {
        let (mut browser, _) = fixture(SavedSeedMode::Load, 2);
        let layout = crate::ui::shell::saved_games::main_menu_saved_game_layout(
            SavedSeedMode::Load,
            800,
            600,
        )
        .browser;
        let action = (layout.action.x + 5, layout.action.y + 5);
        let rect = layout.convert.unwrap();
        let convert = (rect.x + 5, rect.y + 5);
        assert!(click(&mut browser, &layout, convert).is_empty());
        assert!(matches!(
            &click(&mut browser, &layout, action)[..],
            [BrowserInputResult::Cue(PageCue::Button), BrowserInputResult::Outcome(SavedSeedOutcome::Load(path))]
                if *path == *"save0.bin"
        ));
        browser.entries[1].loadable = false;
        browser.entries[1].migratable = true;
        let geometry = ShellListGeometry::new(layout.list, 2, 0, ListMetrics::scaled(layout.scale));
        let row = geometry.row(1);
        let old_save = (row.x + 2, row.y + 2);
        click(&mut browser, &layout, old_save);
        assert_eq!(
            browser.ui.prop(BROWSER_DIALOG, ACTION, Prop::Label),
            Some(&Value::Text("GUI:Load".into()))
        );
        assert!(key(&mut browser, Some(KeyCode::Enter), None).is_empty());
        assert!(matches!(
            &click(&mut browser, &layout, old_save)[..],
            [BrowserInputResult::Outcome(SavedSeedOutcome::Load(path))] if *path == *"save1.bin"
        ));
        assert!(matches!(
            &click(&mut browser, &layout, action)[..],
            [BrowserInputResult::Cue(PageCue::Button), BrowserInputResult::Outcome(SavedSeedOutcome::Load(path))]
                if *path == *"save1.bin"
        ));
        assert!(matches!(&click(&mut browser, &layout, convert)[..],
            [BrowserInputResult::Cue(PageCue::Button), BrowserInputResult::Outcome(SavedSeedOutcome::BeginConvert(source))]
                if *source == *"save1.bin"));
        browser.entries[1].migratable = false;
        assert!(click(&mut browser, &layout, convert).is_empty());
        assert!(!browser.is_naming_conversion());
    }


    #[test]
    fn a_disabled_load_takes_no_press_and_setups_buttons_take_theirs() {
        let (mut browser, layout) = fixture(SavedSeedMode::Load, 0);
        assert!(!browser.action_enabled());
        assert!(
            click(
                &mut browser,
                &layout,
                (layout.action.x + 5, layout.action.y + 5)
            )
            .is_empty()
        );

        let layout = crate::ui::skirmish_shell::compute_setups_layout(640, 480);
        let (mut browser, _) = fixture(SavedSeedMode::Save, 1);
        browser.select(1);
        let delete = layout.delete.unwrap();
        assert!(matches!(
            &click(&mut browser, &layout, (delete.x + delete.w - 4, delete.y + 4))[..],
            [BrowserInputResult::Cue(PageCue::Button), BrowserInputResult::Outcome(SavedSeedOutcome::Delete(path))]
                if *path == *"save0.bin"
        ));
    }

    #[test]
    fn load_status_help_follows_the_cursor_again_once_the_box_goes() {
        let (mut browser, layout) = fixture(SavedSeedMode::Load, 2);
        let over = (layout.list.x + 5, layout.list.y + 5);
        pointer(&mut browser, &layout, (800, 600), over, None);
        assert_eq!(browser.hovered_help(), Some("STT:LoadList"));
        browser.show_prompt(error());
        assert_eq!(browser.hovered_help(), None);
        browser.take_prompt();
        pointer(&mut browser, &layout, (800, 600), over, None);
        assert_eq!(browser.hovered_help(), Some("STT:LoadList"));
    }

    #[test]
    fn typing_is_limited_and_a_press_off_the_edit_takes_its_focus() {
        let (mut browser, layout) = fixture(SavedSeedMode::Save, 0);
        key(&mut browser, None, Some(&"x".repeat(100)));
        assert_eq!(browser.edit().units.len(), 79);
        key(&mut browser, Some(KeyCode::Backspace), None);
        key(&mut browser, None, Some(":"));
        assert_eq!(browser.edit().units[78], u16::from(b':'));
        click(
            &mut browser,
            &layout,
            (layout.back.x - 2, layout.back.y - 2),
        );
        key(&mut browser, None, Some("y"));
        assert_eq!(browser.edit().units.len(), 79);
        assert!(!browser.edit().focused);
    }
}
