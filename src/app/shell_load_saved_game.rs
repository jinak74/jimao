use std::path::{Path, PathBuf};

use winit::keyboard::KeyCode;

use super::{App, AppState};
use crate::app::frontend::load_saved_game_render::EDIT_FONT_PIXELS;
use crate::app::frontend::shell_layout::load_saved_game_layout;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::SaveRepository;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::ui::campaign_shell::CAMPAIGN_DIALOG;
use crate::ui::shell::saved_file_input;
use crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE;
use crate::ui::skirmish_shell::{SavedSeedBrowserState, SavedSeedMode};

impl App {

    pub(super) fn open_load_saved_game_page(state: &mut AppState) {
        let retain_campaign = state.frontend.shell_route == ShellRoute::Campaign
            && state.frontend.shell_controller.root_in(CAMPAIGN_DIALOG).is_some();
        Self::destroy_current_shell_dialog(&mut state.frontend);

        let rows = super::shell_saved_seeds::saved_browser_rows(
            &load_saved_game_layout(&state.renderer.gpu, &state.frontend).browser,
        );
        let browser = Self::open_saved_game_rows(
            &state.match_state,
            &state.process_assets,
            &state.persistence.repository,
            SavedSeedMode::Load,
            rows,
            None,
        );
        state.frontend.load_saved_game = Some(browser);

        Self::load_saved_game_pointer(state, None);
        let dialog = LOAD_SAVED_GAME_PAGE.dialog;
        if retain_campaign {
            state.frontend.shell_route = ShellRoute::LoadSavedGame;
            state.frontend.shell_controller.push(dialog);
        } else {
            Self::show_shell_page(&mut state.frontend, ShellRoute::LoadSavedGame, dialog);
        }
    }

    pub(super) fn commit_load_saved_game_back(
        frontend: &mut FrontendState,
        repository: &SaveRepository,
    ) {
        frontend.load_saved_game = None;
        if frontend.shell_controller.root_in(CAMPAIGN_DIALOG).is_some() {
            frontend.shell_controller.close(LOAD_SAVED_GAME_PAGE.dialog);
            frontend.shell_route = ShellRoute::Campaign;
        } else {
            Self::return_to_headquarters(frontend);
        }
    }

    fn load_saved_game_pointer(state: &mut AppState, down: Option<bool>) {
        let layout = load_saved_game_layout(&state.renderer.gpu, &state.frontend);
        let extent = (
            state.renderer.gpu.config.width,
            state.renderer.gpu.config.height,
        );
        let pointer = state.match_state.input.cursor_px();
        if let Some(browser) = state.frontend.load_saved_game.as_mut() {
            let results =
                saved_file_input::pointer(browser, &layout.browser, extent, pointer, down);
            Self::apply_saved_game_input(state, results);
        }
    }

    pub(super) fn handle_load_saved_game_mouse(state: &mut AppState, pressed: bool) {
        Self::load_saved_game_pointer(state, Some(pressed));
    }

    pub(super) fn handle_load_saved_game_mouse_move(state: &mut AppState) {
        Self::load_saved_game_pointer(state, None);

        state.frontend.shell_status_line.repaint();
    }

    pub(super) fn load_saved_game_leaves_escape(
        load_saved_game: Option<&SavedSeedBrowserState<PathBuf>>,
    ) -> bool {
        load_saved_game
            .is_some_and(|browser| browser.prompt.is_none() && !browser.is_naming_conversion())
    }

    pub(super) fn handle_load_saved_game_key(
        state: &mut AppState,
        code: Option<KeyCode>,
        text: Option<&str>,
    ) {
        if let Some(browser) = state.frontend.load_saved_game.as_mut() {
            let results = saved_file_input::key(browser, code, text);
            Self::apply_saved_game_input(state, results);
        }
    }

    pub(super) fn update_load_saved_game_scroll(
        renderer: &RendererState,
        frontend: &mut FrontendState,
    ) {
        let layout = load_saved_game_layout(&renderer.gpu, frontend);
        let extent = (renderer.gpu.config.width, renderer.gpu.config.height);
        let Some(art) = renderer.headquarters_art.as_ref() else {
            return;
        };
        if let Some(browser) = frontend.load_saved_game.as_mut() {
            let scale = layout.browser.scale.factor();
            saved_file_input::update(browser, &layout.browser, extent, |text| {
                (art.font.width(text, EDIT_FONT_PIXELS * scale, false) / scale).ceil() as u32
            });
        }
    }

    pub(crate) fn finish_load_saved_game_from_menu(
        frontend: &mut FrontendState,
        presentation: &mut MatchPresentationState,
        process_assets: &ProcessAssets,
        path: &Path,
        result: Result<(), crate::app::persistence::PreparedLoadError>,
    ) {
        let Err(error) = result else {
            frontend.load_saved_game = None;
            if frontend.campaign.is_some() {
                frontend.campaign = None;
                frontend.campaign_art = None;
                frontend.shell_controller.close(LOAD_SAVED_GAME_PAGE.dialog);
                frontend.shell_controller.close(CAMPAIGN_DIALOG);
            }
            return;
        };
        Self::report_saved_game_load_error(frontend, presentation, process_assets, path, &error);
    }

    pub(crate) fn load_saved_game_status_key(
        load_saved_game: Option<&SavedSeedBrowserState<PathBuf>>,
    ) -> Option<String> {
        (load_saved_game?.hovered_help()).map(str::to_owned)
    }

    pub(super) fn current_save_description(
        match_state: &MatchState,
        process_assets: &ProcessAssets,
    ) -> String {
        if match_state.session_mode() == crate::app::match_runtime::session::SessionMode::Campaign {
            match_state.campaign_names.save_title()
        } else {
            process_assets.csf_label("GUI:SkirmishGame", "Skirmish Game")
        }
    }

    pub(super) fn open_saved_game_rows(
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        repository: &SaveRepository,
        mode: SavedSeedMode,
        visible_rows: usize,
        conversion_source: Option<PathBuf>,
    ) -> SavedSeedBrowserState<PathBuf> {
        let other_version = crate::i18n::tr("JIM:SaveFromOtherVersion");
        let mut description = if conversion_source.is_some() {
            String::new()
        } else {
            Self::current_save_description(match_state, process_assets)
        };
        let entries = repository
            .browser_entries()
            .into_iter()
            .map(|(entry, last_write_time)| {
                if conversion_source.as_ref() == Some(&entry.path) {
                    description = entry.header.description.clone();
                }
                let mut row = saved_game_row(entry, last_write_time, mode, &other_version);

                row.visible |= conversion_source.is_some();
                row
            })
            .collect();

        let empty = process_assets.csf_label("TXT_EMPTY_SLOT", "[EMPTY SLOT]");
        let mut browser = SavedSeedBrowserState::open_rows(
            mode,
            entries,
            description.into(),
            empty.into(),
            crate::map::rmg::saved_seeds::new_slot_file_time(crate::util::time::SystemTime::now()),
            visible_rows,
        );
        if let Some(source) = conversion_source {
            browser.set_conversion_source(source, visible_rows);
        }
        browser
    }
}

fn saved_game_row(
    entry: crate::app::persistence::SaveEntry,
    last_write_time: u64,
    mode: SavedSeedMode,
    other_version: &str,
) -> crate::ui::skirmish_shell::SavedSeedBrowserRow<PathBuf> {
    let loadable = entry.header.is_compatible();
    let migratable = mode == SavedSeedMode::Load
        && crate::app::persistence::SaveRepository::can_migrate(&entry.header);
    let description = if loadable {
        entry.header.description
    } else {
        format!("{} {other_version}", entry.header.description)
    };
    crate::ui::skirmish_shell::SavedSeedBrowserRow {
        visible: loadable || mode != SavedSeedMode::Save,
        loadable,
        migratable,
        file_name: Some(entry.path),
        description: description.into(),
        last_write_time,
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::sim::snapshot::GameSnapshot;
    use crate::ui::skirmish_shell::SavedSeedBrowserState;

    #[test]
    fn a_save_from_another_build_stays_listed_for_load_and_delete_but_not_loadable() {
        let bytes = GameSnapshot::save_validated(
            &crate::sim::world::Simulation::new(),
            0,
            0,
            "Old campaign",
            0,
        );
        let mut header = GameSnapshot::read_header(&bytes).unwrap();
        header.layout = 0;
        let path = PathBuf::from("old.bin");
        let open = |mode| {
            let entry = crate::app::persistence::SaveEntry {
                path: path.clone(),
                header: header.clone(),
            };
            SavedSeedBrowserState::open_rows(
                mode,
                vec![saved_game_row(entry, 5, mode, "(other version)")],
                "Current".into(),
                "[EMPTY SLOT]".into(),
                9,
                4,
            )
        };
        for mode in [SavedSeedMode::Load, SavedSeedMode::Delete] {
            let browser = open(mode);
            let row = browser.selected_entry().expect("the old save is listed");
            assert_eq!(row.file_name.as_ref(), Some(&path));
            assert!(!row.loadable);
            assert!(!row.migratable);
            assert_eq!(
                row.description.display_text(),
                "Old campaign (other version)"
            );
        }
        assert!(
            open(SavedSeedMode::Save)
                .entries
                .iter()
                .all(|row| row.file_name.is_none()),
            "Save offers only the new slot"
        );
    }
}
