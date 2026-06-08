use crate::app::match_runtime::state::MatchState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::audio::sfx::SfxPlayer;
use crate::util::time::{Duration, Instant};

use crate::app::AppState;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::menu_page::MenuPageSpec;

use crate::app::frontend::state::FrontendState;
use crate::render::gpu::GpuContext;
pub(crate) use crate::ui::shell::slide::{
    ColumnDraw, PanelArt, ShellFrameWave, SlideColumn, WaveDirection,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShellSlideKind {

    MainMenu,

    MoviesAndCredits,

    MovieList,

    Mods,

    Skirmish,

    Campaign,

    LoadSavedGame,

    Options,

    Keyboard,


    ChooseMap,

    Score,

    RandomMap,
}

impl ShellSlideKind {

    pub(crate) fn dialog_id(self) -> DialogResourceId {
        DialogResourceId(match self {
            ShellSlideKind::MainMenu => 0x00E2,
            ShellSlideKind::MoviesAndCredits => 0x0101,
            ShellSlideKind::MovieList => 0x0129,
            ShellSlideKind::Mods => crate::ui::mods_shell::DIALOG.0,
            ShellSlideKind::Skirmish => 0x0102,
            ShellSlideKind::Campaign => 0x0094,
            ShellSlideKind::LoadSavedGame => 0x00B7,
            ShellSlideKind::Options => 0x00D5,
            ShellSlideKind::Keyboard => 0x00A3,
            ShellSlideKind::ChooseMap => 0x006B,
            ShellSlideKind::Score => 0x0108,
            ShellSlideKind::RandomMap => 0x0105,
        })
    }

    pub(crate) fn column(self, rows: u32, page: Option<&MenuPageSpec>) -> SlideColumn {
        let spec = crate::ui::shell::slide::slide_spec_for(self.dialog_id())
            .expect("rendered shell dialog must have a slide column");
        let page = page.filter(|page| page.dialog == self.dialog_id());

        let top_buttons = page.map_or_else(
            || match self {
                ShellSlideKind::Options => {
                    crate::ui::main_menu_dialogs::options::shell::OPTIONS_PAGE
                        .stacked
                        .len() as u32
                }
                ShellSlideKind::Skirmish => spec.top_buttons + 2,
                ShellSlideKind::LoadSavedGame => {
                    crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE
                        .stacked
                        .len() as u32
                }
                _ => spec.top_buttons,
            },
            |page| page.stacked.len() as u32,
        );
        let mut column = crate::ui::shell::slide::SlideDialogSpec {
            top_buttons,
            ..spec
        }
        .column(rows);
        if self == Self::MainMenu {
            column.button_above_back = crate::ui::main_menu_shell::HAS_EDITION_SWITCH;
        }
        column
    }
}

fn new_wave(
    gpu: &GpuContext,
    frontend: &FrontendState,
    kind: ShellSlideKind,
    direction: WaveDirection,
) -> ShellFrameWave {

    let config = &gpu.config;
    let (width, height) = (config.width as i32, config.height as i32);
    let fitted = crate::app::frontend::shell_layout::fills_window(gpu)
        || (kind == ShellSlideKind::MainMenu
            && !crate::ui::main_menu_shell::retail_column_fits(width, height))
        || (kind == ShellSlideKind::Options
            && !crate::ui::main_menu_dialogs::options::shell::retail_column_fits(width, height));
    let (width, height) = if fitted {
        (
            crate::ui::shell::geom::SHELL_BASE_W,
            crate::ui::shell::geom::SHELL_BASE_H,
        )
    } else {
        (width, height)
    };
    let rows = crate::ui::shell::geom::right_panel_rects(width, height)
        .tile_count
        .max(1) as u32;
    let page = match kind {

        ShellSlideKind::Campaign => (frontend.campaign.as_ref())
            .and_then(|campaign| campaign.menu().list())
            .map(|_| &crate::ui::campaign_shell::ares_list::PAGE),
        _ => None,
    };
    let mut column = kind.column(rows, page);

    if kind == ShellSlideKind::Skirmish && frontend.skirmish_shell_state.is_wide() {
        column.top_buttons += 1;
    }
    if kind == ShellSlideKind::Options
        && let Some(dialog) = frontend.options_dialog.as_ref()
        && let Some((top_buttons, button_above_back)) =
            crate::ui::main_menu_dialogs::options::shell::launcher_slide_column(dialog.category())
    {
        column.top_buttons = top_buttons;
        column.button_above_back = button_above_back;
    }
    ShellFrameWave::new(column, direction, Instant::now())
}

pub(crate) type ShellExitThen = Box<dyn FnOnce(&mut AppState)>;

pub(crate) struct ShellExit {
    wave: ShellFrameWave,

    kind: ShellSlideKind,

    then: ShellExitThen,

    completed_at: Option<Instant>,
}

impl std::fmt::Debug for ShellExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellExit")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

const CAMPAIGN_VOICE_WAIT: Duration = Duration::from_millis(3000);

pub(crate) enum ShellExitStart {

    Sliding,

    Immediate(ShellExitThen),

    AlreadyLeaving,
}

pub(crate) fn begin_shell_exit(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    kind: ShellSlideKind,
    then: ShellExitThen,
) -> ShellExitStart {
    if frontend.shell_exit.is_some() {
        return ShellExitStart::AlreadyLeaving;
    }
    if current_shell_slide_target(frontend, match_state) != Some(kind)
        || frontend.shell_slide_active_shell != Some(kind)
        || frontend.shell_first_paint_slide.is_some()
    {
        return ShellExitStart::Immediate(then);
    }
    frontend.shell_exit = Some(ShellExit {
        wave: new_wave(&renderer.gpu, frontend, kind, WaveDirection::SlideOut),
        kind,
        then,
        completed_at: None,
    });
    ShellExitStart::Sliding
}

impl ShellExit {

    fn advance(&mut self, now: Instant) -> bool {
        self.wave.advance(now);
        self.wave.is_complete()
    }
}

pub(crate) fn advance_shell_exit(
    _platform: &PlatformState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    sfx_player: &mut Option<SfxPlayer>,
    now: Instant,
) -> Option<ShellExitThen> {
    let kind = frontend.shell_exit.as_ref()?.kind;
    if current_shell_slide_target(frontend, match_state) != Some(kind) {
        frontend.shell_exit = None;
        return None;
    }
    let exit = frontend.shell_exit.as_mut()?;
    if !exit.advance(now) {
        return None;
    }
    if kind == ShellSlideKind::Campaign {

        let completed_at = *exit.completed_at.get_or_insert(now);
        if now < completed_at + CAMPAIGN_VOICE_WAIT
            && crate::app::App::campaign_voice_playing(sfx_player)
        {
            return None;
        }
    }
    frontend.shell_exit.take().map(|exit| exit.then)
}

pub(crate) fn shell_exit_wave(
    shell_exit: &Option<crate::app::frontend::shell_transition::ShellExit>,
    kind: ShellSlideKind,
) -> Option<&ShellFrameWave> {
    shell_exit
        .as_ref()
        .filter(|exit| exit.kind == kind)
        .map(|exit| &exit.wave)
}

pub(crate) fn hold_shell_exit_for_capture(
    shell_exit: &mut Option<crate::app::frontend::shell_transition::ShellExit>,
) {
    if let Some(exit) = shell_exit.as_mut() {
        exit.wave.hold_for_capture();
    }
}

pub(crate) fn shell_slide_running(frontend: &FrontendState) -> bool {
    frontend.shell_first_paint_slide.is_some() || frontend.shell_exit.is_some()
}

pub(crate) fn invalidate_main_menu_dialog_instance(frontend: &mut FrontendState) {
    frontend.shell_slide_active_shell = None;
    frontend.shell_first_paint_slide = None;

    frontend
        .shell_controller
        .restart_instance(crate::ui::main_menu_shell::MAIN_MENU_DIALOG);
}

pub(crate) fn drive_shell_entry(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    now: Instant,
) -> Option<ShellSlideKind> {
    let target = current_shell_slide_target(frontend, match_state);
    let previous = frontend.shell_slide_active_shell;
    if target != previous {
        frontend.shell_slide_active_shell = target;
        frontend.shell_first_paint_slide = None;
        if let Some(kind) = target {

            frontend.shell_monitor = Default::default();
            frontend.shell_page_title.reset();
            frontend.shell_status_line.reset();
            let wave = new_wave(&renderer.gpu, frontend, kind, WaveDirection::SlideIn);
            frontend.shell_first_paint_slide = Some(wave);
            crate::app::App::play_shell_slide_in_sound(
                frontend,
                match_state,
                process_assets,
                sfx_player,
            );
        }
    }
    let kind = target?;
    let wave = frontend.shell_first_paint_slide.as_mut()?;
    wave.advance(now);
    if !wave.is_complete() {
        return None;
    }
    frontend.shell_first_paint_slide = None;

    crate::app::App::play_shell_slide_completion_sound(
        frontend,
        match_state,
        process_assets,
        sfx_player,
    );
    show_completion(
        renderer,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        kind,
        now,
    );
    Some(kind)
}

fn show_completion(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    kind: ShellSlideKind,
    now: Instant,
) {
    use crate::app::frontend::menu_page_render::active_page_title_text;
    let heading = match kind {

        ShellSlideKind::Skirmish => {
            let (title, game_type, map_label) =
                crate::app::frontend::skirmish_shell_render::skirmish_right_panel_label_strings(
                    frontend,
                    process_assets,
                );
            let statics = &mut frontend.skirmish_shell_state.statics;
            return statics.show(&title, &game_type, &map_label, now);
        }

        ShellSlideKind::ChooseMap | ShellSlideKind::RandomMap => {
            let title = active_page_title_text(frontend, process_assets, kind);
            let shell = &mut frontend.skirmish_shell_state;
            let statics = if kind == ShellSlideKind::ChooseMap {
                shell
                    .choose_map_modal
                    .as_mut()
                    .map(|modal| &mut modal.statics)
            } else {
                shell
                    .random_map_setup_modal
                    .as_mut()
                    .map(|setup| &mut setup.statics)
            };
            if let Some(statics) = statics {
                statics.show(&title, now);
            }
            return;
        }

        ShellSlideKind::MainMenu => {
            crate::app::frontend::main_menu_shell_render::main_menu_title_text(process_assets)
                .into_owned()
        }
        _ => active_page_title_text(frontend, process_assets, kind),
    };

    frontend.shell_page_title.set_text(&heading, now);
    frontend.shell_page_title.start(now);
    frontend.shell_status_line.start(now);
}

pub(crate) fn blocks_shell_input(frontend: &FrontendState) -> bool {

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if frontend.browser_exit_pending {
        return true;
    }
    frontend.quit_cascade.is_some() || shell_slide_running(frontend)
}

pub(crate) fn current_shell_slide_target(
    _frontend: &FrontendState,
    _match_state: &MatchState,
) -> Option<ShellSlideKind> {
    None
}

pub(crate) fn skirmish_slide_target(
    shell: &crate::ui::skirmish_shell::SkirmishShellState,
) -> Option<ShellSlideKind> {
    use crate::ui::skirmish_shell::SkirmishShellDialog;
    Some(match shell.top_dialog()? {

        SkirmishShellDialog::Skirmish | SkirmishShellDialog::Setups => ShellSlideKind::Skirmish,
        SkirmishShellDialog::ChooseMap => ShellSlideKind::ChooseMap,
        SkirmishShellDialog::RandomMap | SkirmishShellDialog::SeedBrowser => {
            ShellSlideKind::RandomMap
        }
    })
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_skirmish_stack_slides_only_the_dialog_that_shows() {
        use crate::ui::skirmish_shell::{
            ChooseMapModalState, ChooseMapPrompt, ChooseMapSelection, RandomMapSetupModalState,
            SavedSeedBrowserState, SavedSeedMode, SkirmishShellState,
            compute_choose_map_modal_layout,
        };
        let mut shell = SkirmishShellState::default();
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::Skirmish)
        );
        let chooser = compute_choose_map_modal_layout(800, 600);
        shell.choose_map_modal = Some(ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            1,
            None,
            &[],
            &[],
            &chooser,
        ));
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::ChooseMap)
        );

        shell.choose_map_modal.as_mut().unwrap().hide();
        let options = crate::map::rmg::options::RmgOptions {
            seed: 1,
            ..Default::default()
        };
        shell.random_map_setup_modal = Some(RandomMapSetupModalState::open(options, None, false));
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::RandomMap)
        );

        shell.saved_seed_browser = Some(SavedSeedBrowserState::open(
            SavedSeedMode::Load,
            Vec::new(),
            "".into(),
            "".into(),
            0,
            1,
        ));
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::RandomMap)
        );
        shell.saved_seed_browser = None;

        shell.random_map_setup_modal = None;
        let chooser = shell.choose_map_modal.as_mut().unwrap();
        chooser.message_box = Some(ChooseMapPrompt {
            selection: ChooseMapSelection {
                mode: 1.into(),
                record_index: Some(0),
            },
            kind: crate::ui::skirmish_shell::ChooseMapPromptKind::EjectAi,
        });
        assert_eq!(skirmish_slide_target(&shell), None);

        assert!(shell.choose_map_modal.as_mut().unwrap().close_prompt());
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::ChooseMap)
        );
    }

    #[test]
    fn a_teardown_slide_shows_every_tick_before_its_result() {

        let t0 = Instant::now();
        let mut exit = ShellExit {
            wave: ShellFrameWave::new(
                ShellSlideKind::MovieList.column(9, None),
                WaveDirection::SlideOut,
                t0,
            ),
            kind: ShellSlideKind::MovieList,
            then: Box::new(|_| {}),
            completed_at: None,
        };
        for tick in 1..=17u64 {
            assert!(
                !exit.advance(t0 + Duration::from_millis(30 * tick)),
                "tick {tick}"
            );
        }

        assert!(exit.wave.button_draws().iter().all(|draw| draw.frame == 10));
        assert!(exit.advance(t0 + Duration::from_millis(30 * 18)));
    }

    #[test]
    fn shell_kinds_resolve_their_slide_columns() {
        let top_and_bottom = |kind: ShellSlideKind| {
            let column = kind.column(9, None);
            (column.top_buttons, column.bottom_button, column.map_button)
        };
        assert_eq!(top_and_bottom(ShellSlideKind::MainMenu), (5, true, false));
        assert_eq!(
            ShellSlideKind::MainMenu.column(9, None).button_above_back,
            crate::ui::main_menu_shell::HAS_EDITION_SWITCH
        );
        assert_eq!(
            top_and_bottom(ShellSlideKind::Mods),
            (
                crate::ui::mods_shell::PAGE.stacked.len() as u32,
                true,
                false
            )
        );
        assert_eq!(
            top_and_bottom(ShellSlideKind::MoviesAndCredits),
            (3, true, false)
        );
        assert_eq!(top_and_bottom(ShellSlideKind::MovieList), (1, true, false));

        assert_eq!(top_and_bottom(ShellSlideKind::Skirmish), (4, true, true));

        assert_eq!(
            crate::ui::shell::slide::slide_spec_for(DialogResourceId(0x00D5))
                .unwrap()
                .top_buttons,
            2
        );
        let mods = u32::from(crate::ui::main_menu_dialogs::options::HAS_MODS);
        assert_eq!(
            top_and_bottom(ShellSlideKind::Options),
            (7 + mods, true, false)
        );
    }
}
