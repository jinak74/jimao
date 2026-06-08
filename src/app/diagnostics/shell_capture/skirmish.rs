use super::*;
use crate::app::App;
use crate::app::shell_route::ShellRoute;
use crate::skirmish_launch::LaunchCountry;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PresentedShell {
    Other,
    Headquarters,
    MainMenu,
    SinglePlayer,
    MoviesAndCredits,
    MovieList,
    Mods,
    FullscreenMovie,
    CreditsRoll,
    Skirmish,
    Campaign,
    LoadSavedGame,
    Options,
    Keyboard,
    JolWelcome,
    JolLogin,
    JolLobby,
    JolOptions,
    JolSoundOptions,
    JolAutoLoginQuery,
    JolLocale,
    JolMyInformation,
    JolBuddyList,
    JolQuickMatch,
    JolAddBuddyQuery,
    Score,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    MainMenu,
    Skirmish,

    SlideOut,

    Chooser,

    ChooserReturn,

    RandomMap,

    RandomMapCancel,

    RandomMapEject,

    Starting,

    Quitting,

    Defeating,

    Scoring,

    Diplomacy,

    InGameMenu,

    Continuing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadingTarget {

    Blank,

    FirstFrame,

    AfterQuit,

    DefeatScore,

    DefeatContinue,

    Diplomacy,

    InGameMenu(InGameMenuTarget),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InGameMenuTarget {

    Menu,

    Options,

    Sound,

    Keyboard,

    AbortConfirm,
}

impl InGameMenuTarget {

    fn state(self) -> crate::ui::pause_menu::InGameMenuState {
        use crate::ui::pause_menu::InGameMenuState;
        match self {
            Self::Menu | Self::Options => InGameMenuState::Menu,
            Self::Sound => InGameMenuState::Sound,
            Self::Keyboard => InGameMenuState::Keyboard,
            Self::AbortConfirm => InGameMenuState::AbortConfirm,
        }
    }
}

const IN_GAME_MENU_SETTLE_FRAMES: u32 = 2;

const QUIT_AFTER_FRAMES: u32 = 30;

const START_GAME_POINT: (i32, i32) = (720, 262);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChooserTarget {

    Steady,

    Entry(u32),

    Return,

    Eject,

    RandomMap(RandomMapTarget),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RandomMapTarget {

    Steady,

    Entry(u32),

    Hover((i32, i32)),

    CancelEntry(u32),

    CancelSteady,

    UseMap,

    SeedBrowserReturn,

    SeedBrowser,

    ListOpen,

    Eject(crate::ui::skirmish_shell::ChooseMapPromptButton),

    EjectBox,
}

#[derive(Default)]
pub(super) struct SkirmishCapture {
    phase: Phase,
    route: Vec<Value>,
    selected_scene: Option<Value>,
    last_presented: Option<PresentedShell>,

    slide_out_tick: Option<u32>,

    entry_tick: Option<u32>,
    entry_seen: bool,
    entry_held: bool,
    chooser: Option<ChooserTarget>,

    pointer_rested: bool,

    hover: Option<(i32, i32)>,
    hovered: bool,

    side: i32,
    country: Option<LaunchCountry>,

    window: Option<(u32, u32)>,

    game_options: bool,
    game_options_opened: bool,

    setups: bool,

    switch_layout: bool,

    browser_box: bool,

    create_random_map_hovered: bool,

    generate_pressed: bool,

    save_pressed: bool,

    second_ai_added: bool,
    players_set: bool,
    eject_seen: bool,

    answer_rested: bool,
    loading: Option<LoadingTarget>,
    in_game_frames: u32,

    diplomacy_frames: u32,

    menu_input: Option<super::movies::abort_return::AbortReturnInput>,

    menu_opened: bool,

    menu_frames: u32,
    deploy_sent: bool,
    sell_sent: bool,
}

#[derive(Clone, Copy)]
struct CaptureGuard {
    main_menu_screen: bool,
    surface: (u32, u32),
    failed: bool,
    developer_shortcut: bool,
    software_cursor: bool,
    cursor: (f32, f32),
    expected_cursor: (f32, f32),
    interaction_active: bool,
}

impl CaptureGuard {
    fn validate(self) -> Result<()> {
        ensure!(self.main_menu_screen, "skirmish capture left the shell");
        ensure!(
            self.surface == (EXPECTED_WIDTH, EXPECTED_HEIGHT),
            "skirmish capture surface changed"
        );
        ensure!(
            !self.failed && !self.developer_shortcut,
            "skirmish capture encountered fallback or a developer shortcut"
        );
        ensure!(self.software_cursor, "software cursor unavailable");
        ensure!(self.cursor == self.expected_cursor, "capture cursor moved");
        ensure!(
            !self.interaction_active,
            "skirmish capture encountered modal, editing or interaction state"
        );
        Ok(())
    }
}

fn guard(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    chooser: Option<ChooserTarget>,
    loading: bool,
    expected_cursor: (f32, f32),
    keyboard_open: bool,
    window: Option<(u32, u32)>,
) -> Result<()> {
    let shell = &frontend.skirmish_shell_state;

    let main_menu_dialog = if keyboard_open {
        frontend.shell_message_box.is_some() || frontend.options_dialog.is_some()
    } else {
        frontend.main_menu_dialog_open()
    };
    CaptureGuard {
        main_menu_screen: frontend.screen == GameScreen::MainMenu
            || (loading
                && matches!(
                    frontend.screen,
                    GameScreen::Loading | GameScreen::InGame | GameScreen::MissionResult { .. }
                )),

        surface: Some(match window {
            Some(_) => (renderer.gpu.config.width, renderer.gpu.config.height),
            None => (
                renderer.render_width(&frontend.screen),
                renderer.render_height(&frontend.screen),
            ),
        })
        .filter(|&surface| window != Some(surface))
        .unwrap_or((EXPECTED_WIDTH, EXPECTED_HEIGHT)),
        failed: frontend.main_menu_shell_error.is_some(),
        developer_shortcut: false,
        software_cursor: (frontend.screen == GameScreen::MainMenu
            && renderer.headquarters_art.is_some())
            || crate::app::state::use_software_cursor(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            ),

        cursor: if loading && frontend.screen != GameScreen::Loading {
            window.map_or(
                (EXPECTED_CURSOR_X as f32, EXPECTED_CURSOR_Y as f32),
                |_| expected_cursor,
            )
        } else {
            (match_state.input.cursor_x, match_state.input.cursor_y)
        },
        expected_cursor,
        interaction_active: main_menu_dialog
            || frontend.quit_cascade.is_some()
            || (shell.choose_map_modal.is_some() && chooser.is_none())
            || (shell.random_map_setup_modal.is_some()
                && !matches!(chooser, Some(ChooserTarget::RandomMap(_))))
            || (!matches!(
                chooser,
                Some(
                    ChooserTarget::Eject
                        | ChooserTarget::RandomMap(
                            RandomMapTarget::Eject(_) | RandomMapTarget::EjectBox
                        )
                )
            ) && shell
                .choose_map_modal
                .as_ref()
                .is_some_and(|modal| modal.message_box.is_some()))
            || shell.validation_modal.is_some()
            || (shell.saved_seed_browser.is_some()
                && !matches!(
                    chooser,
                    Some(ChooserTarget::RandomMap(
                        RandomMapTarget::SeedBrowserReturn | RandomMapTarget::SeedBrowser
                    ))
                ))
            || (frontend.random_map_generation.is_some()
                && !matches!(
                    chooser,
                    Some(ChooserTarget::RandomMap(
                        RandomMapTarget::UseMap
                            | RandomMapTarget::SeedBrowserReturn
                            | RandomMapTarget::SeedBrowser
                            | RandomMapTarget::Eject(_)
                            | RandomMapTarget::EjectBox
                    ))
                ))
            || (frontend.shell_controller.top_id()
                == Some(crate::ui::skirmish_shell::page::DIALOG)
                && (frontend.shell_controller.gui().popup().is_some()
                    || frontend.shell_controller.gui().pressed().is_some()))
            || frontend
                .shell_controller
                .focused_control(crate::ui::skirmish_shell::page::DIALOG)
                == Some(0x6A0),
    }
    .validate()
}

fn pin_match_setup(
    skirmish_shell_state: &mut SkirmishShellState,
    side: i32,
    country: Option<LaunchCountry>,
) {
    use crate::skirmish_launch::{AiDifficulty, LaunchStartPosition};
    use crate::ui::skirmish_shell::SkirmishAiRowType;
    let shell = skirmish_shell_state;
    shell.player_country = country.unwrap_or(match side {
        0 => LaunchCountry::America,
        1 => LaunchCountry::Russia,
        _ => LaunchCountry::Yuri,
    });
    shell.player_country_random = false;
    shell.player_color_index = 0;
    shell.player_color_claimed = true;
    shell.player_start_position = LaunchStartPosition::Position(0);
    shell.player_team = -2;
    for (index, row) in shell.opponents.iter_mut().enumerate() {
        if index == 0 {
            row.enabled = true;
            row.row_type = SkirmishAiRowType::Easy;
            row.difficulty = AiDifficulty::Easy;
            row.country = LaunchCountry::Russia;
            row.country_random = false;
            row.color_index = 1;
            row.color_claimed = true;
            row.start_position = LaunchStartPosition::Position(1);
            row.team = -2;
        } else {

            row.enabled = false;
            row.row_type = SkirmishAiRowType::None;
            row.country_random = true;
            row.color_claimed = false;
            row.start_position = LaunchStartPosition::Auto;
        }
    }
}

fn selected_scene(frontend: &FrontendState) -> Result<Value> {
    let shell = &frontend.skirmish_shell_state;
    let map = frontend
        .scenario_catalog
        .shell_maps()
        .get(shell.selected_map_idx)
        .context("skirmish capture has no selected map")?;
    let preview = frontend
        .skirmish_preview_texture
        .as_ref()
        .context("selected map preview is unavailable for this capture checkpoint")?;
    ensure!(
        preview.selected_map_idx == shell.selected_map_idx
            && preview.setup_preview_generation.is_none(),
        "capture preview belongs to another selection"
    );
    Ok(json!({
        "map_file": map.file_name, "map_label": map.display_name,
        "map_capacity": map.player_capacity, "mode_id": shell.selected_mode.id,
        "preview": { "width": preview.width, "height": preview.height },
        "parsed_map_sha256": crate::util::sha256::sha256_hex(format!("{map:?}").as_bytes()),
        "parsed_map_hash_encoding": "Rust Debug representation; diagnostic identity only",
        "player": {
            "name": shell.player_name, "country": format!("{:?}", shell.player_country),
            "country_random": shell.player_country_random, "color": shell.player_color_index,
            "color_claimed": shell.player_color_claimed,
            "start": format!("{:?}", shell.player_start_position), "team": shell.player_team
        },
        "opponents": shell.opponents.iter().enumerate().map(|(index, row)| json!({
            "visible": crate::ui::skirmish_shell::player_row_visible(shell, frontend.scenario_catalog.shell_maps(), index + 1),
            "enabled": row.enabled, "type": format!("{:?}", row.row_type),
            "country": format!("{:?}", row.country), "country_random": row.country_random,
            "color": row.color_index, "color_claimed": row.color_claimed,
            "start": format!("{:?}", row.start_position), "team": row.team
        })).collect::<Vec<_>>(),
        "options": {
            "credits": shell.starting_credits, "speed": shell.game_speed, "units": shell.unit_count,
            "short_game": shell.short_game, "super_weapons": shell.super_weapons,
            "build_off_ally": shell.build_off_ally, "crates": shell.crates,
            "mcv_redeploy": shell.mcv_redeploy
        }
    }))
}

fn entry_wave_tick(frontend: &FrontendState, kind: ShellSlideKind) -> Option<u32> {
    if frontend.shell_slide_active_shell != Some(kind) {
        return None;
    }
    frontend
        .shell_first_paint_slide
        .as_ref()
        .map(|wave| wave.tick())
}

impl SkirmishCapture {

    pub(super) fn on_side(&mut self, side: i32, country: Option<u16>) {
        self.side = side;
        self.country =
            country.and_then(|index| LaunchCountry::ALL.get(usize::from(index)).copied());
    }

    pub(super) fn in_window(&mut self, width: u32, height: u32) {
        let window = (width, height);
        self.window = (window != (EXPECTED_WIDTH, EXPECTED_HEIGHT)).then_some(window);
    }

    pub(super) fn slide_out(tick: u32) -> Self {
        Self {
            slide_out_tick: Some(tick),
            ..Self::default()
        }
    }

    pub(super) fn entry(tick: u32) -> Self {
        Self {
            entry_tick: Some(tick),
            ..Self::default()
        }
    }

    pub(super) fn chooser(target: ChooserTarget) -> Self {
        Self {
            chooser: Some(target),
            ..Self::default()
        }
    }

    pub(super) fn loading(target: LoadingTarget) -> Self {
        Self {
            loading: Some(target),
            ..Self::default()
        }
    }

    pub(super) fn hover(point: (i32, i32)) -> Self {
        Self {
            hover: Some(point),
            ..Self::default()
        }
    }

    pub(super) fn game_options() -> Self {
        Self {
            game_options: true,
            ..Self::default()
        }
    }

    pub(super) fn setups() -> Self {
        Self {
            game_options: true,
            setups: true,
            ..Self::default()
        }
    }

    pub(super) fn with_browser_box(self) -> Self {
        Self {
            browser_box: true,
            ..self
        }
    }

    pub(super) fn switch_layout() -> Self {
        Self {
            game_options: true,
            switch_layout: true,
            ..Self::default()
        }
    }

    pub(super) fn random_map(target: RandomMapTarget) -> Self {
        Self::chooser(ChooserTarget::RandomMap(target))
    }

    fn rest_point(&self) -> (i32, i32) {
        let hover = match self.chooser {
            Some(ChooserTarget::RandomMap(RandomMapTarget::Hover(point))) => Some(point),
            _ => self.hover,
        };
        let neutral = self
            .window
            .map_or((EXPECTED_CURSOR_X, EXPECTED_CURSOR_Y), |(w, h)| (w / 2, h / 2));
        hover
            .filter(|_| self.hovered)
            .unwrap_or((neutral.0 as i32, neutral.1 as i32))
    }

    fn create_random_map_point(&self, state: &AppState) -> (i32, i32) {
        let layout = crate::app::frontend::shell_layout::choose_map_layout(
            &state.renderer,
            &state.frontend,
        );
        let button = layout.rect(0x583);
        (button.x + button.w / 2, button.y + button.h / 2)
    }

    fn set_pointer(input: &mut MatchInputState, point: (i32, i32)) {
        input.cursor_x = point.0 as f32;
        input.cursor_y = point.1 as f32;
    }

    fn guard(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        persistence: &PersistenceState,
    ) -> Result<()> {
        let rest = self.rest_point();
        guard(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            self.chooser,
            matches!(
                self.phase,
                Phase::Starting
                    | Phase::Quitting
                    | Phase::Defeating
                    | Phase::Scoring
                    | Phase::Continuing
                    | Phase::Diplomacy
                    | Phase::InGameMenu
            ),
            (rest.0 as f32, rest.1 as f32),
            self.keyboard_open(&match_state.match_presentation),
            self.window,
        )
    }

    fn keyboard_open(&self, match_presentation: &MatchPresentationState) -> bool {
        self.loading == Some(LoadingTarget::InGameMenu(InGameMenuTarget::Keyboard))
            && self.phase == Phase::InGameMenu
            && match_presentation.in_game_menu == crate::ui::pause_menu::InGameMenuState::Keyboard
    }

    fn open_chooser(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let layout =
            crate::app::frontend::shell_layout::skirmish_layout(&state.renderer, &state.frontend);
        let button = layout
            .statics
            .get(0x5AA)
            .context("skirmish setup has no Choose Map button")?;
        Self::click_setup(state, button);
        Self::set_pointer(&mut state.match_state.input, self.rest_point());
        ensure!(
            Self::chooser_settled(&state.frontend),
            "Choose Map did not open the map chooser"
        );
        self.route
            .push(json!({"dialog": 0x102, "frame": frame, "action": "ChooseMap"}));
        Ok(())
    }

    fn click_setup(state: &mut AppState, rect: crate::ui::shell::geom::RectPx) {
        Self::set_pointer(
            &mut state.match_state.input,
            (rect.x + rect.w / 2, rect.y + rect.h / 2),
        );
        App::handle_skirmish_shell_mouse_move(state);
        App::handle_skirmish_shell_mouse_down(state);
        App::handle_skirmish_shell_mouse_up(state);
    }

    fn use_catalog_map(
        &mut self,
        state: &mut AppState,
        frame: u32,
        capacity_matches: impl Fn(i32) -> bool,
    ) -> Result<usize> {
        let layout = crate::app::frontend::shell_layout::choose_map_layout(
            &state.renderer,
            &state.frontend,
        );
        fn chooser(
            frontend: &FrontendState,
        ) -> Option<&crate::ui::skirmish_shell::ChooseMapModalState> {
            frontend.skirmish_shell_state.choose_map_modal.as_ref()
        }
        let (wanted, record, capacity, file) = {
            let modal = chooser(&state.frontend).context("map chooser closed before selection")?;
            let records = state.frontend.scenario_catalog.records();
            modal
                .filtered_record_indices
                .iter()
                .enumerate()
                .find_map(|(row, &index)| {
                    let record = records.get(index)?;
                    capacity_matches(record.player_capacity)
                        .then(|| (row, index, record.player_capacity, record.file_name.clone()))
                })
                .context("the selected game mode has no map with the required capacity")?
        };

        let list_point = (
            layout.map_list.x + layout.map_list.w / 2,
            layout.map_list.y + layout.map_list.h / 2,
        );
        let row = loop {
            let modal = chooser(&state.frontend).context("map chooser closed while scrolling")?;
            let top = modal.map_top_index;
            let geometry = modal.map_geometry(&layout);
            if let Some(visible) = wanted
                .checked_sub(top)
                .filter(|&row| row < geometry.visible_rows)
            {
                break geometry.row(visible);
            }
            Self::set_pointer(&mut state.match_state.input, list_point);
            ensure!(
                App::handle_skirmish_shell_mouse_wheel(
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    if wanted < top { 1.0 } else { -1.0 },
                ),
                "map list could not scroll to {file}"
            );
        };
        click_chooser(state, (row.x + row.w / 2, row.y + row.h / 2));
        ensure!(
            chooser(&state.frontend).and_then(|modal| modal.selected_record_index()) == Some(record),
            "clicking map row {wanted} did not select {file}"
        );
        let button = layout.rect(0x6C5);
        click_chooser(state, (button.x + button.w / 2, button.y + button.h / 2));
        Self::set_pointer(&mut state.match_state.input, self.rest_point());
        self.route.push(json!({"dialog": 0x6b, "frame": frame, "action": "Use Map", "row": wanted,
            "map": file, "map_capacity": capacity}));
        Ok(record)
    }

    fn defeat_route(&self) -> bool {
        matches!(
            self.loading,
            Some(LoadingTarget::DefeatScore | LoadingTarget::DefeatContinue)
        )
    }

    fn local_entity(
        frontend: &FrontendState,
        match_state: &MatchState,
        wanted: impl Fn(&crate::rules::object_type::ObjectType) -> bool,
    ) -> Option<u64> {
        let owner = crate::app::input::commands::preferred_local_owner_name(match_state)?;
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        let rules = crate::app::state::active_rules(frontend, match_state)?;
        sim.entities()
            .values_sorted()
            .filter(|entity| sim.interner().resolve(entity.owner()) == owner)
            .find(|entity| {
                sim.interner()
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(&wanted)
            })
            .map(|entity| entity.stable_id())
    }

    fn lose_the_game(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        persistence: &PersistenceState,
        frame: u32,
    ) -> Result<()> {
        if matches!(frontend.screen, GameScreen::MissionResult { .. }) {
            ensure!(
                App::score_shell_active(frontend),
                "the defeat reached a result screen without the score page"
            );
            let page = frontend.score_page.as_ref().context("score page missing")?;
            let rows: Vec<Value> = page
                .model
                .rows
                .iter()
                .map(|row| {
                    json!({"name": row.name, "rgb": row.rgb, "kills": row.kills,
                        "losses": row.losses, "built": row.built, "score": row.score})
                })
                .collect();
            self.route.push(
                json!({"dialog": 0x108, "frame": frame, "action": "score page",
                "title_key": page.model.title_key, "game": page.model.game_number,
                "seconds": page.model.elapsed_seconds, "side": page.model.side, "rows": rows}),
            );
            self.phase = Phase::Scoring;
            return Ok(());
        }
        let owner = crate::app::input::commands::preferred_local_owner_name(match_state)
            .context("no local owner in the game")?;
        if !self.deploy_sent {
            let mcv = Self::local_entity(frontend, match_state, |object| {
                object.deploys_into.is_some()
            })
            .context("the local player has no MCV")?;
            crate::app::input::commands::schedule_command(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                &owner,
                crate::sim::command::Command::DeployMcv { entity_id: mcv },
            );
            self.route.push(json!({"screen": "in game", "frame": frame,
                "action": "deploy MCV", "entity": mcv}));
            self.deploy_sent = true;
        } else if !self.sell_sent
            && let Some(yard) =
                Self::local_entity(frontend, match_state, |object| object.construction_yard)
        {
            crate::app::input::commands::schedule_command(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                &owner,
                crate::sim::command::Command::SellBuilding { entity_id: yard },
            );
            self.route.push(json!({"screen": "in game", "frame": frame,
                "action": "sell Construction Yard", "entity": yard}));
            self.sell_sent = true;
        }
        Ok(())
    }

    fn score_settled(frontend: &FrontendState) -> bool {
        App::score_shell_active(frontend)
    }

    pub(super) fn timeout(&self) -> std::time::Duration {
        if matches!(
            self.loading,
            Some(
                LoadingTarget::AfterQuit
                    | LoadingTarget::DefeatScore
                    | LoadingTarget::DefeatContinue
                    | LoadingTarget::Diplomacy
                    | LoadingTarget::InGameMenu(_)
            )
        ) {
            std::time::Duration::from_secs(180)
        } else {
            std::time::Duration::from_secs(60)
        }
    }

    fn chooser_settled(frontend: &FrontendState) -> bool {
        let shell = &frontend.skirmish_shell_state;
        frontend.shell_exit.is_none()
            && shell.random_map_setup_modal.is_none()
            && shell.saved_seed_browser.is_none()
            && shell.choose_map_modal.as_ref().is_some_and(|modal| {
                !modal.is_hidden() && modal.message_box.is_none()
            })
    }

    fn random_map_settled(frontend: &FrontendState) -> bool {
        let shell = &frontend.skirmish_shell_state;
        frontend.shell_exit.is_none()
            && shell.random_map_setup_modal.is_some()
            && shell.saved_seed_browser.is_none()
    }

    fn show_browser_box(state: &mut AppState) {
        use crate::ui::skirmish_shell::{SavedSeedPrompt, SavedSeedPromptPurpose as Purpose};
        fn question<I>() -> SavedSeedPrompt<I> {
            SavedSeedPrompt {
                purpose: Purpose::EmptyDescription,
                body: "You must enter a description!".into(),
                affirmative: "Yes".into(),
                negative: Some("No".into()),
            }
        }
        let shell = &mut state.frontend.skirmish_shell_state;
        if let Some(browser) = shell.saved_seed_browser.as_mut() {
            browser.show_prompt(question());
        } else if let Some(browser) = shell.setups_browser.as_mut() {
            browser.show_prompt(question());
        }

        App::handle_skirmish_shell_mouse_move(state);
    }

    fn seed_browser_step(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let shell = &state.frontend.skirmish_shell_state;
        let browsing = shell.saved_seed_browser.is_some();
        if browsing
            && self.chooser == Some(ChooserTarget::RandomMap(RandomMapTarget::SeedBrowser))
        {
            if self.browser_box && !self.pointer_rested {
                Self::show_browser_box(state);
            }
            self.pointer_rested = true;
            return Ok(());
        }
        if self.pointer_rested {
            ensure!(!browsing, "the seed browser stayed open after Back");
            ensure!(
                state.frontend.shell_first_paint_slide.is_none(),
                "closing the seed browser replayed 0x105's entry slide"
            );
            return Ok(());
        }
        let centre =
            |rect: crate::ui::skirmish_shell::RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);

        if browsing {
            let back = crate::app::frontend::shell_layout::saved_seed_layout(
                &state.renderer,
                &state.frontend,
                crate::ui::skirmish_shell::SavedSeedMode::Save,
            )
            .back;
            Self::set_pointer(&mut state.match_state.input, centre(back));
            App::saved_seed_browser_pointer(
                state.platform.game_config.as_ref(),
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio.sfx_player,
                Some(true),
            );
            App::saved_seed_browser_pointer(
                state.platform.game_config.as_ref(),
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio.sfx_player,
                Some(false),
            );
            Self::set_pointer(&mut state.match_state.input, self.rest_point());
            self.pointer_rested = true;
            self.route
                .push(json!({"dialog": 0x2b4, "frame": frame, "action": "Back"}));
            return Ok(());
        }
        if !Self::random_map_settled(&state.frontend) {
            return Ok(());
        }
        let generated = shell
            .random_map_setup_modal
            .as_ref()
            .is_some_and(|setup| setup.generated && !setup.generating);
        let setup = crate::app::frontend::shell_layout::random_map_setup_layout(
            &state.renderer,
            &state.frontend,
        );
        let press = if !self.generate_pressed {
            self.generate_pressed = true;
            Some((centre(setup.rect(0x620)), "GenerateMap"))
        } else if generated && !self.save_pressed {
            self.save_pressed = true;
            Some((centre(setup.rect(0x6C3)), "SaveMap"))
        } else {
            None
        };
        if let Some((point, action)) = press {
            Self::set_pointer(&mut state.match_state.input, point);
            App::handle_skirmish_shell_mouse_move(state);
            App::handle_random_map_setup_mouse_down(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
            let steps = App::handle_random_map_setup_mouse_up(
                &state.platform,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio.sfx_player,
            );
            for step in steps {
                App::apply_step(state, step);
            }
            Self::set_pointer(&mut state.match_state.input, self.rest_point());
            self.route
                .push(json!({"dialog": 0x105, "frame": frame, "action": action}));
            if action == "SaveMap" {
                ensure!(
                    state
                        .frontend
                        .skirmish_shell_state
                        .saved_seed_browser
                        .is_some(),
                    "Save Map did not open the seed browser"
                );
            }
        }
        Ok(())
    }

    fn use_map_step(&mut self, state: &mut AppState, frame: u32, min_players: bool) {
        let setup = crate::app::frontend::shell_layout::random_map_setup_layout(
            &state.renderer,
            &state.frontend,
        );
        let centre = |rect: crate::ui::shell::geom::RectPx| {
            (rect.x + rect.w / 2, rect.y + rect.h / 2)
        };
        let generated = state
            .frontend
            .skirmish_shell_state
            .random_map_setup_modal
            .as_ref()
            .is_some_and(|setup| setup.generated && !setup.generating);
        let press = if min_players && !self.players_set {
            self.players_set = true;
            let track = setup.control_rects[5];
            Some(((track.x + 3, track.y + track.h / 2), "Players 2"))
        } else if !self.generate_pressed {
            self.generate_pressed = true;
            Some((centre(setup.rect(0x620)), "GenerateMap"))
        } else if generated && !self.pointer_rested {
            self.pointer_rested = true;
            Some((centre(setup.rect(0x6C5)), "UseMap"))
        } else {
            None
        };
        if let Some((point, action)) = press {
            Self::set_pointer(&mut state.match_state.input, point);
            App::handle_skirmish_shell_mouse_move(state);
            App::handle_random_map_setup_mouse_down(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
            let steps = App::handle_random_map_setup_mouse_up(
                &state.platform,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio.sfx_player,
            );
            for step in steps {
                App::apply_step(state, step);
            }
            Self::set_pointer(&mut state.match_state.input, self.rest_point());
            self.route
                .push(json!({"dialog": 0x105, "frame": frame, "action": action}));
        }
    }

    fn add_second_ai(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        for slot in 0..2 {
            if !state.frontend.skirmish_shell_state.opponents[slot].is_active() {
                Self::set_easy_ai(state, slot)?;
                self.route.push(json!({"dialog": 0x102, "frame": frame,
                    "action": "Add Easy AI", "seat": slot + 2}));
            }
        }
        Self::set_pointer(&mut state.match_state.input, self.rest_point());
        self.second_ai_added = true;
        self.selected_scene = Some(selected_scene(&state.frontend)?);
        Ok(())
    }

    fn set_easy_ai(state: &mut AppState, slot: usize) -> Result<()> {
        use crate::ui::skirmish_shell::{SkirmishAiRowType, SkirmishComboId, SkirmishComboItem};
        let id = SkirmishComboId::AiType(slot);
        let layout =
            crate::app::frontend::shell_layout::skirmish_layout(&state.renderer, &state.frontend);
        let face = crate::ui::skirmish_shell::combo_rect(
            &layout,
            &state.frontend.skirmish_shell_state,
            id,
        )
        .with_context(|| format!("AI seat {} has no type combo", slot + 2))?;
        Self::click_setup(state, crate::ui::skirmish_shell::combo_face_rect(face, layout.scale));
        let shell = &state.frontend.skirmish_shell_state;
        let maps = state.frontend.scenario_catalog.shell_maps();
        let gui = state.frontend.shell_controller.gui();
        let popup = gui
            .popup()
            .and_then(|node| gui.combo_drop_down(node))
            .map(|list| list.popup)
            .with_context(|| format!("AI seat {}'s type list did not open", slot + 2))?;
        let easy = crate::ui::skirmish_shell::combo_items(shell, maps, id)
            .iter()
            .position(|item| *item == SkirmishComboItem::AiType(SkirmishAiRowType::Easy))
            .context("the AI type list has no Easy row")?;
        let row = popup.row_rect(easy).context("Easy is outside the AI type popup")?;
        Self::click_setup(state, row);
        ensure!(
            state.frontend.skirmish_shell_state.opponents[slot].row_type == SkirmishAiRowType::Easy,
            "AI seat {} did not take Easy", slot + 2
        );
        Ok(())
    }

    fn open_game_options(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let (id, action) = match (self.setups, self.switch_layout) {
            (true, _) => (0x7102, "Setups"),
            (_, true) => (0x7107, "Switch Layout"),
            _ => (0x7101, "Game Options"),
        };
        let panel_map = state.frontend.skirmish_shell_state.panel_map;
        let button =
            crate::app::frontend::shell_layout::skirmish_layout(&state.renderer, &state.frontend)
                .statics
                .get(id)
                .with_context(|| format!("0x102 has no {action}"))?;
        Self::set_pointer(
            &mut state.match_state.input,
            (button.x + button.w / 2, button.y + button.h / 2),
        );
        App::handle_skirmish_shell_mouse_down(state);
        App::handle_skirmish_shell_mouse_up(state);
        Self::set_pointer(&mut state.match_state.input, self.rest_point());
        let shell = &state.frontend.skirmish_shell_state;
        let opened = match (self.setups, self.switch_layout) {
            (true, _) => shell.setups_browser.is_some(),
            (_, true) => shell.panel_map != panel_map,
            _ => shell.game_options.is_some(),
        };
        ensure!(opened, "{action} did not change the page");
        if self.browser_box {
            Self::show_browser_box(state);
        }
        self.game_options_opened = true;
        self.route
            .push(json!({"dialog": 0x102, "frame": frame, "action": action}));
        Ok(())
    }

    fn check_short_game(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let layout =
            crate::app::frontend::shell_layout::skirmish_layout(&state.renderer, &state.frontend);
        let rect = (layout.statics.get(0x54E)).context("0x102 has no Short Game box")?;
        let icon = crate::ui::skirmish_shell::checkbox_icon_rect(rect, layout.scale);
        Self::set_pointer(
            &mut state.match_state.input,
            (icon.x + icon.w / 2, icon.y + icon.h / 2),
        );
        App::handle_skirmish_shell_mouse_down(state);
        App::handle_skirmish_shell_mouse_up(state);
        Self::set_pointer(&mut state.match_state.input, self.rest_point());
        ensure!(
            state.frontend.skirmish_shell_state.short_game,
            "the Short Game box did not take the click"
        );
        self.selected_scene = Some(selected_scene(&state.frontend)?);
        self.route
            .push(json!({"dialog": 0x102, "frame": frame, "action": "check Short Game"}));
        Ok(())
    }

    fn eject_step(
        &mut self,
        state: &mut AppState,
        answer: Option<crate::ui::skirmish_shell::ChooseMapPromptButton>,
        frame: u32,
    ) -> Result<()> {
        let shell = &state.frontend.skirmish_shell_state;

        if !self.pointer_rested || shell.random_map_setup_modal.is_some() {
            if Self::random_map_settled(&state.frontend) {
                self.use_map_step(state, frame, true);
                if let Some(setup) = state
                    .frontend
                    .skirmish_shell_state
                    .random_map_setup_modal
                    .as_ref()
                {
                    ensure!(setup.options.num_players == 2, "Players did not reach 2");
                }
            }
            return Ok(());
        }
        ensure!(
            shell
                .choose_map_modal
                .as_ref()
                .is_some_and(|modal| modal.message_box.is_some()),
            "Use Map on the two-player random map did not ask to eject AI players"
        );
        ensure!(
            shell.top_dialog().is_none()
                && state.frontend.shell_first_paint_slide.is_none()
                && state.frontend.shell_exit.is_none(),
            "a dialog shows or slides behind the eject box"
        );
        if !self.eject_seen {
            self.eject_seen = true;
            self.route.push(json!({"dialog": 0x6b, "frame": frame,
                "action": "eject box over no dialog"}));
            return Ok(());
        }
        let Some(answer) = answer else {
            return Ok(());
        };
        let prompt = shell
            .choose_map_modal
            .as_ref()
            .and_then(|modal| modal.message_box)
            .context("missing map capacity prompt")?;
        ensure!(
            prompt.kind == crate::ui::skirmish_shell::ChooseMapPromptKind::EjectAi,
            "the two-seat map did not open the AI capacity prompt"
        );
        let previous_map = shell.selected_map_idx;
        let shell_box = prompt.shell_box(String::new(), String::new(), String::new());
        let size = (
            state.renderer.render_width(&state.frontend.screen) as i32,
            state.renderer.render_height(&state.frontend.screen) as i32,
        );
        let parts = crate::app::frontend::skirmish_shell_render::skirmish_parts(&shell_box, size);
        use crate::ui::shell::modal::control::{CANCEL, OK};
        use crate::ui::skirmish_shell::ChooseMapPromptButton;
        let id = match answer {
            ChooseMapPromptButton::Ok => OK,
            ChooseMapPromptButton::Cancel => CANCEL,
        };
        let button = parts.rect_of(id).context("missing map capacity prompt button")?;
        Self::set_pointer(
            &mut state.match_state.input,
            (button.x + button.w / 2, button.y + button.h / 2),
        );
        App::handle_choose_map_prompt_mouse_down(state);
        App::handle_choose_map_prompt_mouse_up(state);
        Self::set_pointer(&mut state.match_state.input, self.rest_point());
        let shell = &state.frontend.skirmish_shell_state;
        match answer {
            ChooseMapPromptButton::Ok => {
                ensure!(
                    shell.choose_map_modal.is_none()
                        && state.frontend.shell_exit.is_none()
                        && crate::ui::skirmish_shell::selected_player_rows(
                            shell,
                            state.frontend.scenario_catalog.shell_maps(),
                        ) == 2
                        && shell.opponents[0].is_active()
                        && !shell.opponents[1].is_active(),
                    "OK did not apply the two-seat map and remove the extra AI"
                );
            }
            ChooseMapPromptButton::Cancel => {
                ensure!(
                    Self::chooser_settled(&state.frontend)
                        && shell.selected_map_idx == previous_map
                        && shell.opponents[..2].iter().all(|opponent| opponent.is_active()),
                    "Cancel did not return to the chooser while preserving the original map and AIs"
                );
            }
        }
        self.route.push(json!({"dialog": 0x6b, "frame": frame,
            "action": format!("eject box {answer:?}")}));
        self.phase = Phase::RandomMapEject;
        Ok(())
    }

    fn hold_entry(
        &mut self,
        frontend: &mut FrontendState,
        kind: ShellSlideKind,
        target: u32,
        dialog: u16,
        frame: u32,
    ) -> Result<()> {
        match entry_wave_tick(frontend, kind) {
            Some(tick) => {
                self.entry_seen = true;
                ensure!(
                    tick <= target,
                    "{dialog:#x} entry slide passed tick {target}"
                );
                if tick == target && !self.entry_held {
                    if let Some(wave) = frontend.shell_first_paint_slide.as_mut() {
                        wave.hold_for_capture();
                    }
                    self.entry_held = true;
                    self.route.push(json!({"dialog": dialog, "frame": frame,
                        "action": "hold entry slide", "tick": tick}));
                }
            }
            None => ensure!(
                !self.entry_seen || frontend.shell_slide_active_shell != Some(kind),
                "{dialog:#x} entry slide ended before capture"
            ),
        }
        Ok(())
    }

    pub(super) fn after_present(
        &mut self,
        state: &mut AppState,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if matches!(self.phase, Phase::Quitting | Phase::Continuing)
            && state.frontend.screen == GameScreen::MainMenu
        {

            state.match_state.input.cursor_x = EXPECTED_CURSOR_X as f32;
            state.match_state.input.cursor_y = EXPECTED_CURSOR_Y as f32;
        }
        self.guard(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.persistence,
        )?;
        self.last_presented = Some(rendered);
        match (self.phase, rendered) {
            (Phase::MainMenu, PresentedShell::Headquarters) => {
                ensure!(
                    state.frontend.shell_route == ShellRoute::MainMenu,
                    "skirmish capture did not start from the headquarters home"
                );
                self.route
                    .push(json!({"page": "headquarters", "frame": frame, "action": "Skirmish"}));
                App::open_skirmish_setup(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &state.persistence.options_profile,
                );
                self.phase = Phase::Skirmish;
            }

            (Phase::Skirmish, PresentedShell::Other | PresentedShell::Skirmish)
                if self.entry_tick.is_some() =>
            {
                let target = self.entry_tick.context("entry phase without a tick")?;
                match entry_wave_tick(&state.frontend, ShellSlideKind::Skirmish) {
                    Some(tick) => {
                        self.entry_seen = true;
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target && !self.entry_held {
                            if let Some(wave) = state.frontend.shell_first_paint_slide.as_mut() {
                                wave.hold_for_capture();
                            }
                            self.entry_held = true;
                            self.route.push(json!({"dialog": 0x102, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                        }
                    }
                    None => ensure!(
                        !self.entry_seen,
                        "Skirmish entry slide ended before capture"
                    ),
                }
            }
            (Phase::Skirmish, PresentedShell::Skirmish) => {
                if self.settled(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                )? && self.selected_scene.is_none()
                {
                    self.selected_scene = Some(selected_scene(&state.frontend)?);
                } else if let Some(point) = self
                    .hover
                    .filter(|_| self.selected_scene.is_some() && !self.hovered)
                {
                    state.match_state.input.cursor_x = point.0 as f32;
                    state.match_state.input.cursor_y = point.1 as f32;
                    App::handle_skirmish_shell_mouse_move(state);
                    self.hovered = true;
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "pointer rests", "point": [point.0, point.1]}));
                } else if self.game_options
                    && self.selected_scene.is_some()
                    && !self.game_options_opened
                {
                    self.open_game_options(state, frame)?;
                } else if self.selected_scene.is_some() && self.slide_out_tick.is_some() {
                    let step = App::handle_skirmish_back(&mut state.frontend);
                    App::apply_step(state, step);
                    ensure!(
                        state.frontend.shell_exit.is_some(),
                        "Skirmish Back did not start its teardown slide"
                    );
                    self.route
                        .push(json!({"dialog": 0x102, "frame": frame, "action": "Back"}));
                    self.phase = Phase::SlideOut;
                } else if self.selected_scene.is_some()
                    && self.defeat_route()
                    && !state.frontend.skirmish_shell_state.short_game
                {
                    self.check_short_game(state, frame)?;
                } else if self.selected_scene.is_some() && self.loading.is_some() {
                    pin_match_setup(
                        &mut state.frontend.skirmish_shell_state,
                        self.side,
                        self.country,
                    );
                    self.selected_scene = Some(selected_scene(&state.frontend)?);
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "pin match setup", "selection": self.selected_scene}));

                    state.match_state.input.cursor_x = START_GAME_POINT.0 as f32;
                    state.match_state.input.cursor_y = START_GAME_POINT.1 as f32;
                    App::handle_skirmish_shell_mouse_move(state);
                    let step = App::start_game_from_shell(
                        &state.platform.window,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.persistence.options_profile,
                    );
                    let step = step.context("headquarters rejected the staged skirmish start")?;
                    App::apply_step(state, step);
                    Self::set_pointer(&mut state.match_state.input, self.rest_point());
                    ensure!(
                        state.frontend.screen == GameScreen::Loading
                            || state.frontend.shell_exit.is_some(),
                        "Start Game did not start loading the staged skirmish"
                    );
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "StartGame", "hover": [START_GAME_POINT.0, START_GAME_POINT.1]}));
                    self.phase = Phase::Starting;
                } else if self.selected_scene.is_some()
                    && matches!(
                        self.chooser,
                        Some(ChooserTarget::Eject | ChooserTarget::RandomMap(
                            RandomMapTarget::Eject(_) | RandomMapTarget::EjectBox
                        ))
                    )
                    && !self.second_ai_added
                {
                    let maps = state.frontend.scenario_catalog.shell_maps();
                    if crate::ui::skirmish_shell::selected_player_rows(
                        &state.frontend.skirmish_shell_state,
                        maps,
                    ) < 3
                    {
                        self.open_chooser(state, frame)?;
                        self.use_catalog_map(state, frame, |capacity| capacity >= 3)?;
                        let shell = &state.frontend.skirmish_shell_state;
                        ensure!(
                            shell.choose_map_modal.is_none()
                                && crate::ui::skirmish_shell::selected_player_rows(
                                    shell,
                                    state.frontend.scenario_catalog.shell_maps(),
                                ) >= 3,
                            "Use Map did not apply the larger map for the two-AI fixture"
                        );
                    } else {
                        self.add_second_ai(state, frame)?;
                    }
                } else if self.selected_scene.is_some() && self.chooser.is_some() {
                    self.open_chooser(state, frame)?;
                    self.phase = Phase::Chooser;
                }
            }
            (Phase::Chooser, PresentedShell::Other | PresentedShell::Skirmish) => {
                match self.chooser {
                    Some(ChooserTarget::Entry(target)) => {
                        match entry_wave_tick(&state.frontend, ShellSlideKind::ChooseMap) {
                            Some(tick) => {
                                self.entry_seen = true;
                                ensure!(tick <= target, "0x6B entry slide passed tick {target}");
                                if tick == target && !self.entry_held {
                                    if let Some(wave) =
                                        state.frontend.shell_first_paint_slide.as_mut()
                                    {
                                        wave.hold_for_capture();
                                    }
                                    self.entry_held = true;
                                    self.route.push(json!({"dialog": 0x6b, "frame": frame,
                                        "action": "hold entry slide", "tick": tick}));
                                }
                            }
                            None => ensure!(
                                !self.entry_seen
                                    || state.frontend.shell_slide_active_shell
                                        != Some(ShellSlideKind::ChooseMap),
                                "0x6B entry slide ended before capture"
                            ),
                        }
                    }
                    Some(ChooserTarget::Steady)
                        if !self.pointer_rested && Self::chooser_settled(&state.frontend) =>
                    {
                        App::handle_skirmish_shell_mouse_move(state);
                        self.pointer_rested = true;
                        self.route.push(json!({"dialog": 0x6b, "frame": frame,
                            "action": "pointer rests", "point": [
                                state.match_state.input.cursor_x,
                                state.match_state.input.cursor_y]}));
                    }
                    Some(ChooserTarget::Eject)
                        if Self::chooser_settled(&state.frontend) && !self.pointer_rested =>
                    {
                        let record = self.use_catalog_map(state, frame, |capacity| capacity == 2)?;
                        let prompt = state.frontend.skirmish_shell_state.choose_map_modal
                            .as_ref()
                            .and_then(|modal| modal.message_box);
                        ensure!(
                            prompt.is_some_and(|prompt| {
                                prompt.kind == crate::ui::skirmish_shell::ChooseMapPromptKind::EjectAi
                                    && prompt.selection.record_index == Some(record)
                            }),
                            "Use Map on the two-seat catalog map did not ask to eject AI players"
                        );
                        self.pointer_rested = true;
                    }
                    Some(ChooserTarget::RandomMap(_))
                        if Self::chooser_settled(&state.frontend)
                            && !self.create_random_map_hovered =>
                    {
                        let point = self.create_random_map_point(state);
                        Self::set_pointer(&mut state.match_state.input, point);
                        App::handle_skirmish_shell_mouse_move(state);
                        Self::set_pointer(&mut state.match_state.input, self.rest_point());
                        self.create_random_map_hovered = true;
                    }
                    Some(ChooserTarget::RandomMap(_)) if Self::chooser_settled(&state.frontend) => {
                        let point = self.create_random_map_point(state);
                        let enabled = state.frontend.skirmish_shell_state.choose_map_modal
                            .as_ref()
                            .is_some_and(|modal| modal.random_map_button_enabled());
                        click_chooser(state, point);
                        Self::set_pointer(&mut state.match_state.input, self.rest_point());
                        ensure!(
                            Self::random_map_settled(&state.frontend),
                            "Create Random Map at {point:?} did not open the generator (enabled: {enabled})"
                        );
                        self.route.push(json!({"dialog": 0x6b, "frame": frame,
                            "action": "CreateRandomMap", "opened": "random-map-generator",
                            "click": [point.0, point.1]}));
                        self.phase = Phase::RandomMap;
                    }
                    Some(ChooserTarget::Return) if Self::chooser_settled(&state.frontend) => {
                        let layout = crate::app::frontend::shell_layout::choose_map_layout(
                            &state.renderer,
                            &state.frontend,
                        );
                        let button = layout.rect(0x5C0);
                        let point = (button.x + button.w / 2, button.y + button.h / 2);
                        click_chooser(state, point);
                        Self::set_pointer(&mut state.match_state.input, self.rest_point());
                        ensure!(
                            state.frontend.skirmish_shell_state.choose_map_modal.is_none(),
                            "Cancel in the map chooser did not return to skirmish setup"
                        );
                        self.route
                            .push(json!({"dialog": 0x6b, "frame": frame, "action": "Cancel"}));
                        self.phase = Phase::ChooserReturn;
                    }
                    _ => {}
                }
            }
            (Phase::RandomMap, PresentedShell::Other | PresentedShell::Skirmish) => {
                let Some(ChooserTarget::RandomMap(target)) = self.chooser else {
                    bail!("the random-map phase runs only for random-map targets");
                };
                match target {
                    RandomMapTarget::Entry(target) => {
                        self.hold_entry(
                            &mut state.frontend,
                            ShellSlideKind::RandomMap,
                            target,
                            0x105,
                            frame,
                        )?;
                    }
                    RandomMapTarget::Hover(point)
                        if Self::random_map_settled(&state.frontend) && !self.hovered =>
                    {
                        Self::set_pointer(&mut state.match_state.input, point);
                        App::handle_skirmish_shell_mouse_move(state);
                        self.hovered = true;
                        self.route.push(json!({"dialog": 0x105, "frame": frame,
                            "action": "pointer rests", "point": [point.0, point.1]}));
                    }
                    RandomMapTarget::ListOpen
                        if Self::random_map_settled(&state.frontend) && !self.hovered =>
                    {
                        use crate::ui::skirmish_shell::SetupCombo;
                        let layout = crate::app::frontend::shell_layout::random_map_setup_layout(
                            &state.renderer,
                            &state.frontend,
                        );
                        let terrain = layout.control_rects[SetupCombo::MapType.row()];
                        let size = layout.control_rects[SetupCombo::Size.row()];
                        let arrow = jimao_gui::shell::combobox::combo_arrow_hit_rect(terrain, layout.scale);
                        let point = (size.x + size.w / 2, size.y + size.h / 2);
                        Self::set_pointer(
                            &mut state.match_state.input,
                            (arrow.x + arrow.w / 2, arrow.y + arrow.h / 2),
                        );
                        App::handle_skirmish_shell_mouse_move(state);
                        App::handle_random_map_setup_mouse_down(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        let steps = App::handle_random_map_setup_mouse_up(
                            &state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &mut state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        for step in steps {
                            App::apply_step(state, step);
                        }
                        ensure!(
                            state
                                .frontend
                                .skirmish_shell_state
                                .random_map_setup_modal
                                .as_ref()
                                .is_some_and(|setup| {
                                    crate::ui::skirmish_shell::random_map_page::view(
                                        &state.frontend.shell_controller,
                                        setup,
                                    )
                                    .0
                                    .is_some()
                                }),
                            "Terrain Type's list did not open"
                        );
                        Self::set_pointer(
                            &mut state.match_state.input,
                            point,
                        );
                        App::handle_skirmish_shell_mouse_move(state);
                        self.hovered = true;
                        self.hover = Some(point);
                        self.route.push(json!({"dialog": 0x105, "frame": frame,
                            "action": "open Terrain Type, pointer rests", "point": [
                                point.0, point.1]}));
                    }
                    RandomMapTarget::CancelEntry(_) | RandomMapTarget::CancelSteady
                        if Self::random_map_settled(&state.frontend) =>
                    {
                        let layout = crate::app::frontend::shell_layout::random_map_setup_layout(
                            &state.renderer,
                            &state.frontend,
                        );
                        let cancel = layout.rect(0x5C0);
                        let point = (cancel.x + cancel.w / 2, cancel.y + cancel.h / 2);
                        Self::set_pointer(&mut state.match_state.input, point);
                        App::handle_skirmish_shell_mouse_move(state);
                        App::handle_random_map_setup_mouse_down(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        let steps = App::handle_random_map_setup_mouse_up(
                            &state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &mut state.process_assets,
                            &mut state.audio.sfx_player,
                        );
                        for step in steps {
                            App::apply_step(state, step);
                        }
                        Self::set_pointer(&mut state.match_state.input, self.rest_point());
                        ensure!(
                            Self::chooser_settled(&state.frontend),
                            "Cancel in the random-map generator did not return to the map chooser"
                        );
                        self.route
                            .push(json!({"dialog": 0x105, "frame": frame, "action": "Cancel"}));
                        self.phase = Phase::RandomMapCancel;
                    }
                    RandomMapTarget::UseMap if Self::random_map_settled(&state.frontend) => {
                        self.use_map_step(state, frame, false);
                    }
                    RandomMapTarget::SeedBrowserReturn | RandomMapTarget::SeedBrowser => {
                        self.seed_browser_step(state, frame)?
                    }
                    RandomMapTarget::Eject(answer) => {
                        self.eject_step(state, Some(answer), frame)?
                    }
                    RandomMapTarget::EjectBox => self.eject_step(state, None, frame)?,
                    _ => {}
                }
            }
            (Phase::RandomMapCancel, PresentedShell::Other | PresentedShell::Skirmish) => {
                match self.chooser {
                    Some(ChooserTarget::RandomMap(RandomMapTarget::CancelEntry(target)))
                        if state.frontend.shell_exit.is_none() =>
                    {
                        self.hold_entry(
                            &mut state.frontend,
                            ShellSlideKind::ChooseMap,
                            target,
                            0x6b,
                            frame,
                        )?;
                    }

                    Some(ChooserTarget::RandomMap(RandomMapTarget::CancelSteady))
                        if !self.pointer_rested
                            && Self::chooser_settled(&state.frontend) =>
                    {
                        App::handle_skirmish_shell_mouse_move(state);
                        self.pointer_rested = true;
                        self.route.push(json!({"dialog": 0x6b, "frame": frame,
                            "action": "pointer rests", "point": [
                                state.match_state.input.cursor_x,
                                state.match_state.input.cursor_y]}));
                    }
                    _ => {}
                }
            }
            (Phase::RandomMapEject, PresentedShell::Other | PresentedShell::Skirmish) => {
                let Some(ChooserTarget::RandomMap(RandomMapTarget::Eject(answer))) = self.chooser
                else {
                    bail!("the eject phase runs only for eject targets");
                };
                ensure!(
                    crate::app::frontend::shell_transition::shell_exit_wave(
                        &state.frontend.shell_exit,
                        ShellSlideKind::ChooseMap
                    )
                    .is_none(),
                    "the chooser slid out after the eject box"
                );

                let (dialog, returned) = match answer {
                    crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel => {
                        (0x6b, Self::chooser_settled(&state.frontend))
                    }
                    crate::ui::skirmish_shell::ChooseMapPromptButton::Ok => {
                        (0x102, state.frontend.skirmish_shell_state.choose_map_modal.is_none())
                    }
                };
                if returned && !self.answer_rested {
                    App::handle_skirmish_shell_mouse_move(state);
                    self.answer_rested = true;
                    self.route.push(json!({"dialog": dialog, "frame": frame,
                        "action": "pointer rests", "point": [
                            state.match_state.input.cursor_x,
                            state.match_state.input.cursor_y]}));
                }
            }
            (Phase::Starting, _)
                if self.loading == Some(LoadingTarget::AfterQuit)
                    && state.frontend.screen == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {

                    crate::app::input::abort::activate(
                        &mut state.platform,
                        &state.renderer,
                        &state.diag,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &mut state.persistence,
                        crate::ui::shell::abort::AbortButton::Leave,
                    );
                    self.route.push(json!({"screen": "in game", "frame": frame,
                        "action": "Leave", "in_game_frames": self.in_game_frames}));
                    self.phase = Phase::Quitting;
                }
            }
            (Phase::Starting, _)
                if self.loading == Some(LoadingTarget::Diplomacy)
                    && state.frontend.screen == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    press_diplomacy_tab(state)?;
                    self.route.push(json!({"screen": "in game", "frame": frame,
                        "action": "Tab", "dialog": 0x73, "in_game_frames": self.in_game_frames}));

                    let shell =
                        crate::app::frontend::skirmish_shell_render::current_in_game_shell_layout(
                            &state.platform,
                            &state.renderer,
                            &state.frontend,
                            &state.match_state,
                            &state.persistence,
                        )
                        .context("Diplomacy has no loaded geometry")?;
                    let name = crate::ui::shell::diplomacy::diplomacy_layout(
                        shell.width,
                        shell.height,
                        shell.layout,
                        shell.button_size,
                    )
                    .names[1];
                    let point = (name.x + name.w - 8, name.y + name.h / 2);
                    Self::set_pointer(&mut state.match_state.input, point);
                    crate::app::input::dispatch::handle_cursor_moved_in_game(state);
                    ensure!(
                        crate::app::input::dialog_page::hovered(
                            &state.match_state.match_presentation.dialog_ui
                        ) == Some(crate::ui::shell::diplomacy::DiplomacyControl::Name(1).id()),
                        "the pointer missed row 1's name"
                    );
                    self.route
                        .push(json!({"frame": frame, "action": "pointer rests",
                        "dialog": 0x73, "point": [point.0, point.1]}));
                    self.phase = Phase::Diplomacy;
                }
            }
            (Phase::Diplomacy, _) => {
                ensure!(
                    state.match_state.match_presentation.in_game_menu
                        == crate::ui::pause_menu::InGameMenuState::Diplomacy
                        && crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                            &state.platform,
                            &state.renderer,
                            &state.frontend,
                            &state.match_state,
                            &state.persistence
                        ),
                    "Diplomacy did not present with its required loaded artwork"
                );
                self.diplomacy_frames += 1;
            }
            (Phase::Starting, _)
                if matches!(self.loading, Some(LoadingTarget::InGameMenu(_)))
                    && state.frontend.screen == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    let Some(LoadingTarget::InGameMenu(target)) = self.loading else {
                        bail!("the in-game menu route runs only for menu targets");
                    };

                    use super::movies::abort_return::{AbortGoal, AbortReturnInput};
                    self.menu_input = Some(AbortReturnInput::begin(
                        state,
                        &mut self.route,
                        frame,
                        if target == InGameMenuTarget::AbortConfirm {
                            AbortGoal::Choose(None)
                        } else {
                            AbortGoal::Menu
                        },
                        false,
                    )?);
                    self.phase = Phase::InGameMenu;
                }
            }
            (Phase::InGameMenu, _) => self.in_game_menu_step(state, frame)?,
            (Phase::Starting, _)
                if self.defeat_route() && state.frontend.screen == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    self.phase = Phase::Defeating;
                }
            }
            (Phase::Defeating, _) => self.lose_the_game(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
                frame,
            )?,
            (Phase::Scoring, PresentedShell::Score) if Self::score_settled(&state.frontend) => {
                if self.loading == Some(LoadingTarget::DefeatContinue) {

                    let rect = crate::app::frontend::score_shell_render::control_rect(
                        &state.renderer.gpu,
                        crate::ui::score_shell::CONTINUE_BUTTON,
                        false,
                    ).context("JIMAO scoreboard Continue button missing")?;
                    state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
                    state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
                    App::handle_score_shell_mouse(state, None);
                    App::handle_score_shell_mouse(state, Some(true));
                    App::handle_score_shell_mouse(state, Some(false));
                    state.match_state.input.cursor_x = EXPECTED_CURSOR_X as f32;
                    state.match_state.input.cursor_y = EXPECTED_CURSOR_Y as f32;
                    ensure!(
                        state.frontend.screen == GameScreen::MainMenu && state.frontend.score_page.is_none(),
                        "Continue did not close the scoreboard"
                    );
                    self.route
                        .push(json!({"dialog": 0x108, "frame": frame, "action": "Continue"}));
                    self.phase = Phase::Continuing;
                }
            }
            (Phase::SlideOut, PresentedShell::Skirmish) => {
                let target = self
                    .slide_out_tick
                    .context("slide-out phase without a tick")?;
                let tick = crate::app::frontend::shell_transition::shell_exit_wave(
                    &state.frontend.shell_exit,
                    ShellSlideKind::Skirmish,
                )
                .context("Skirmish teardown ended before capture")?
                .tick();
                ensure!(tick <= target, "teardown slide passed tick {target}");
                if tick == target {
                    crate::app::frontend::shell_transition::hold_shell_exit_for_capture(
                        &mut state.frontend.shell_exit,
                    );
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "hold teardown slide", "tick": tick}));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn in_game_menu_step(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        use crate::ui::main_menu_dialogs::options::{Category, LauncherButton};
        use crate::ui::shell::pause_menu::PauseMenuButton;
        let Some(LoadingTarget::InGameMenu(target)) = self.loading else {
            bail!("the in-game menu phase runs only for menu targets");
        };
        if self.menu_opened {
            ensure!(
                state.match_state.match_presentation.in_game_menu == target.state()
                    && crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                        &state.platform,
                        &state.renderer,
                        &state.frontend,
                        &state.match_state,
                        &state.persistence
                    ),
                "{target:?} did not present with its required loaded artwork"
            );
            self.menu_frames += 1;
            return Ok(());
        }
        if !self
            .menu_input
            .as_mut()
            .context("in-game menu input owner")?
            .after_present(state, &mut self.route, frame)?
        {
            return Ok(());
        }
        match target {
            InGameMenuTarget::Menu | InGameMenuTarget::AbortConfirm => {}
            InGameMenuTarget::Options => {
                let rect = *crate::app::input::pause_menu::current_layout(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                )
                .context("B5 has no loaded hit geometry")?
                .page_column()
                .first()
                .context("B5 shows no Options button")?;
                let point = super::movies::click_in_game(state, rect);
                self.route.push(
                    json!({"frame": frame, "action": "Options", "dialog": 0xb5, "point": point}),
                );
                ensure!(
                    state
                        .match_state
                        .match_presentation
                        .options_page
                        .as_ref()
                        .is_some_and(|page| page.dialog.category() != Category::GameControls),
                    "B5's Options did not show the Options column"
                );
            }
            InGameMenuTarget::Sound => {
                let rect = crate::app::input::pause_menu::options_page_layout(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                )
                .context("Game Controls has no loaded page geometry")?
                .button_rect(LauncherButton::InGameSound)
                .context("Game Controls shows no Sound button")?;
                let point = super::movies::click_in_game(state, rect);
                self.route.push(
                    json!({"frame": frame, "action": "Sound", "dialog": 0xb5, "point": point}),
                );
            }
            InGameMenuTarget::Keyboard => {

                let rect = match crate::app::input::pause_menu::current_layout(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                )
                .and_then(|layout| layout.button(PauseMenuButton::Keyboard))
                {
                    Some(rect) => rect,
                    None => crate::app::input::pause_menu::options_page_layout(
                        &state.platform,
                        &state.renderer,
                        &state.frontend,
                        &state.match_state,
                        &state.persistence,
                    )
                    .and_then(|layout| layout.button_rect(LauncherButton::InGameKeyboard))
                    .context("B5 shows no Keyboard button")?,
                };
                let point = super::movies::click_in_game(state, rect);
                self.route.push(
                    json!({"frame": frame, "action": "Keyboard", "dialog": 0xb5, "point": point}),
                );
            }
        }
        ensure!(
            state.match_state.match_presentation.in_game_menu == target.state(),
            "{target:?} did not open through its button (Sound needs launcher audio)"
        );
        super::movies::MoviesCapture::restore_neutral_pointer(
            &state.renderer.gpu,
            &mut state.match_state.input,
        );
        crate::app::input::dispatch::handle_cursor_moved_in_game(state);
        self.route
            .push(json!({"frame": frame, "action": "pointer rests",
            "point": [state.match_state.input.cursor_x, state.match_state.input.cursor_y]}));
        self.menu_opened = true;
        Ok(())
    }

    fn settled(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        persistence: &PersistenceState,
    ) -> Result<bool> {
        self.guard(platform, renderer, frontend, match_state, persistence)?;
        ensure!(
            frontend.shell_route == ShellRoute::Skirmish,
            "skirmish capture did not reach the Skirmish shell"
        );
        ensure!(
            renderer.headquarters_art.is_some(),
            "headquarters artwork unavailable"
        );
        Ok(frontend.shell_exit.is_none()
            && frontend.skirmish_shell_state.choose_map_modal.is_none())
    }

    pub(super) fn ready(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        persistence: &PersistenceState,
    ) -> Result<bool> {
        ensure!(
            self.entry_tick.is_none() && self.slide_out_tick.is_none()
                && !matches!(self.chooser, Some(ChooserTarget::Entry(_)
                    | ChooserTarget::RandomMap(RandomMapTarget::Entry(_) | RandomMapTarget::CancelEntry(_)))),
            "this checkpoint refers to a retired skirmish lobby slide"
        );
        self.guard(platform, renderer, frontend, match_state, persistence)?;
        if let Some(target) = self.entry_tick {
            return Ok(self.entry_held
                && entry_wave_tick(frontend, ShellSlideKind::Skirmish) == Some(target));
        }
        match self.chooser {
            Some(ChooserTarget::Steady) => {
                return Ok(self.phase == Phase::Chooser
                    && self.pointer_rested
                    && Self::chooser_settled(frontend));
            }
            Some(ChooserTarget::Eject) => {
                return Ok(self.phase == Phase::Chooser
                    && self.pointer_rested
                    && frontend
                        .skirmish_shell_state
                        .choose_map_modal
                        .as_ref()
                        .is_some_and(|modal| modal.message_box.is_some()));
            }
            Some(ChooserTarget::Entry(target)) => {
                return Ok(self.phase == Phase::Chooser
                    && self.entry_held
                    && entry_wave_tick(frontend, ShellSlideKind::ChooseMap) == Some(target));
            }
            Some(ChooserTarget::RandomMap(target)) => {
                return Ok(match target {
                    RandomMapTarget::Steady => {
                        self.phase == Phase::RandomMap && Self::random_map_settled(frontend)
                    }
                    RandomMapTarget::Entry(tick) => {
                        self.phase == Phase::RandomMap
                            && self.entry_held
                            && entry_wave_tick(frontend, ShellSlideKind::RandomMap) == Some(tick)
                    }
                    RandomMapTarget::Hover(_) | RandomMapTarget::ListOpen => {
                        self.phase == Phase::RandomMap
                            && self.hovered
                            && Self::random_map_settled(frontend)
                    }
                    RandomMapTarget::CancelEntry(tick) => {
                        self.phase == Phase::RandomMapCancel
                            && self.entry_held
                            && entry_wave_tick(frontend, ShellSlideKind::ChooseMap) == Some(tick)
                    }
                    RandomMapTarget::UseMap => {
                        self.pointer_rested
                            && frontend.random_map_generation.is_none()
                            && frontend.skirmish_shell_state.choose_map_modal.is_none()
                            && self.last_presented == Some(PresentedShell::Skirmish)
                            && self.settled(
                                platform,
                                renderer,
                                frontend,
                                match_state,
                                persistence,
                            )?
                    }
                    RandomMapTarget::SeedBrowser => {
                        self.phase == Phase::RandomMap
                            && self.pointer_rested
                            && frontend.skirmish_shell_state.saved_seed_browser.is_some()
                    }
                    RandomMapTarget::SeedBrowserReturn => {
                        self.phase == Phase::RandomMap
                            && self.pointer_rested
                            && frontend.skirmish_shell_state.saved_seed_browser.is_none()
                            && Self::random_map_settled(frontend)
                    }
                    RandomMapTarget::CancelSteady => {
                        self.phase == Phase::RandomMapCancel
                            && self.pointer_rested
                            && frontend
                                .skirmish_shell_state
                                .random_map_setup_modal
                                .is_none()
                            && Self::chooser_settled(frontend)
                    }
                    RandomMapTarget::Eject(
                        crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel,
                    ) => {
                        self.phase == Phase::RandomMapEject
                            && self.answer_rested
                            && Self::chooser_settled(frontend)
                    }
                    RandomMapTarget::EjectBox => self.phase == Phase::RandomMap && self.eject_seen,
                    RandomMapTarget::Eject(
                        crate::ui::skirmish_shell::ChooseMapPromptButton::Ok,
                    ) => {
                        self.phase == Phase::RandomMapEject
                            && self.answer_rested
                            && frontend.skirmish_shell_state.choose_map_modal.is_none()
                            && self.last_presented == Some(PresentedShell::Skirmish)
                            && self.settled(
                                platform,
                                renderer,
                                frontend,
                                match_state,
                                persistence,
                            )?
                    }
                });
            }
            Some(ChooserTarget::Return) => {
                return Ok(self.phase == Phase::ChooserReturn
                    && frontend.skirmish_shell_state.choose_map_modal.is_none()
                    && self.last_presented == Some(PresentedShell::Skirmish)
                    && self.settled(platform, renderer, frontend, match_state, persistence)?);
            }
            None => {}
        }
        if self.loading == Some(LoadingTarget::DefeatScore) {
            return Ok(self.phase == Phase::Scoring
                && self.last_presented == Some(PresentedShell::Score)
                && App::score_shell_active(frontend)
                && Self::score_settled(frontend));
        }
        if self.loading == Some(LoadingTarget::DefeatContinue) {
            return Ok(self.phase == Phase::Continuing
                && frontend.screen == GameScreen::MainMenu
                && self.last_presented == Some(PresentedShell::Skirmish)
                && self.settled(platform, renderer, frontend, match_state, persistence)?);
        }
        if self.loading == Some(LoadingTarget::Diplomacy) {
            return Ok(self.phase == Phase::Diplomacy && self.diplomacy_frames >= 2);
        }
        if let Some(LoadingTarget::InGameMenu(target)) = self.loading {

            let keyboard_presented = target != InGameMenuTarget::Keyboard
                || self.last_presented == Some(PresentedShell::Keyboard);
            return Ok(self.phase == Phase::InGameMenu
                && self.menu_opened
                && self.menu_frames >= IN_GAME_MENU_SETTLE_FRAMES
                && keyboard_presented);
        }
        if self.loading == Some(LoadingTarget::AfterQuit) {
            return Ok(self.phase == Phase::Quitting
                && frontend.screen == GameScreen::MainMenu
                && (match_state.input.cursor_x, match_state.input.cursor_y)
                    == (EXPECTED_CURSOR_X as f32, EXPECTED_CURSOR_Y as f32)
                && self.last_presented == Some(PresentedShell::Skirmish)
                && self.settled(platform, renderer, frontend, match_state, persistence)?);
        }
        if let Some(target) = self.loading {
            let next = match target {
                LoadingTarget::Blank => crate::app::loading::pump::NextLoadingFrame::Blank,
                LoadingTarget::FirstFrame
                | LoadingTarget::AfterQuit
                | LoadingTarget::DefeatScore
                | LoadingTarget::DefeatContinue
                | LoadingTarget::Diplomacy
                | LoadingTarget::InGameMenu(_) => {
                    crate::app::loading::pump::NextLoadingFrame::First
                }
            };
            return Ok(self.phase == Phase::Starting
                && frontend.screen == GameScreen::Loading
                && crate::app::loading::pump::next_native_loading_frame(frontend) == Some(next));
        }
        if let Some(target) = self.slide_out_tick {
            return Ok(self.phase == Phase::SlideOut
                && self.last_presented == Some(PresentedShell::Skirmish)
                && crate::app::frontend::shell_transition::shell_exit_wave(
                    &frontend.shell_exit,
                    ShellSlideKind::Skirmish,
                )
                .map(|wave| wave.tick())
                    == Some(target));
        }
        if self.phase != Phase::Skirmish
            || self.last_presented != Some(PresentedShell::Skirmish)
            || self.selected_scene.is_none()
            || self.hover.is_some() != self.hovered
            || self.game_options != self.game_options_opened
        {
            return Ok(false);
        }
        if !self.settled(platform, renderer, frontend, match_state, persistence)? {
            return Ok(false);
        }
        ensure!(
            self.selected_scene.as_ref() == Some(&selected_scene(frontend)?),
            "selected skirmish state changed during capture"
        );
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
    ) -> Value {
        let headquarters = matches!(self.loading, None | Some(LoadingTarget::AfterQuit | LoadingTarget::DefeatScore | LoadingTarget::DefeatContinue));
        let presenter = if headquarters { "headquarters-swapchain" } else { "final-swapchain-after-rgb565" };
        let cursor_policy = if headquarters { "window-cursor" } else { "software-composited" };
        let mut manifest = json!({
            "schema_version": "jimao.skirmish-shell-capture.v1", "checkpoint": request.checkpoint.as_str(),
            "parity_certification": "NONE", "presenter_domain": presenter,
            "surface": {"width": request.width, "height": request.height, "format": format!("{format:?}"),
                "pixel_layout": "BGRA8", "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y, "policy": cursor_policy},
            "route": self.route,
            "dialog_resource_id": match (self.chooser, self.loading) {
                (
                    Some(
                        ChooserTarget::Steady
                        | ChooserTarget::Entry(_)
                        | ChooserTarget::Eject
                        | ChooserTarget::RandomMap(
                            RandomMapTarget::CancelEntry(_)
                            | RandomMapTarget::CancelSteady
                            | RandomMapTarget::Eject(
                                crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel,
                            )
                            | RandomMapTarget::EjectBox,
                        ),
                    ),
                    _,
                ) => Some(0x6b),
                (
                    Some(ChooserTarget::RandomMap(
                        RandomMapTarget::UseMap
                        | RandomMapTarget::Eject(crate::ui::skirmish_shell::ChooseMapPromptButton::Ok),
                    )),
                    _,
                ) => Some(0x102),
                (Some(ChooserTarget::RandomMap(_)), _) => Some(0x105),
                (_, Some(_)) => None,
                _ => Some(0x102),
            },
            "capture_frame": frame,
            "selection": self.selected_scene, "reveals_completed": self.entry_tick.is_none(),
            "ordinary_skirmish_frame": true,
            "input_enrollment": "UNENROLLED; asset/profile bytes require enrollment before native comparison",
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        });

        if let Some(target) = self.loading {
            manifest["loading_frame"] = json!(format!("{target:?}"));
        }
        manifest
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn capture_guard_rejects_each_invalid_boundary() {
        let valid = CaptureGuard {
            main_menu_screen: true,
            surface: (800, 600),
            failed: false,
            developer_shortcut: false,
            software_cursor: true,
            cursor: (400.0, 300.0),
            expected_cursor: (400.0, 300.0),
            interaction_active: false,
        };
        assert!(valid.validate().is_ok());
        for invalid in [
            CaptureGuard {
                main_menu_screen: false,
                ..valid
            },
            CaptureGuard {
                surface: (640, 480),
                ..valid
            },
            CaptureGuard {
                failed: true,
                ..valid
            },
            CaptureGuard {
                developer_shortcut: true,
                ..valid
            },
            CaptureGuard {
                software_cursor: false,
                ..valid
            },
            CaptureGuard {
                cursor: (401.0, 300.0),
                ..valid
            },
            CaptureGuard {
                cursor: (400.0, f32::NAN),
                ..valid
            },
            CaptureGuard {
                interaction_active: true,
                ..valid
            },
        ] {
            assert!(invalid.validate().is_err());
        }
    }
}

pub(super) fn click_chooser(state: &mut AppState, point: (i32, i32)) {
    state.match_state.input.cursor_x = point.0 as f32;
    state.match_state.input.cursor_y = point.1 as f32;
    let (_, step) = App::handle_choose_map_modal_mouse_down(
        &state.platform,
        &state.renderer,
        &mut state.frontend,
        &state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
    );
    if let Some(step) = step {
        App::apply_step(state, step);
    }
    let step = App::handle_choose_map_modal_mouse_up(
        &state.platform,
        &state.renderer,
        &mut state.frontend,
        &state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
    );
    if let Some(step) = step {
        App::apply_step(state, step);
    }
}

pub(super) fn press_diplomacy_tab(state: &mut AppState) -> Result<()> {
    let tab = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab);
    for edge in [
        winit::event::ElementState::Pressed,
        winit::event::ElementState::Released,
    ] {
        let paused_at_event = state.match_state.paused();
        crate::app::input::keyboard::in_game_key_edge(
            state,
            crate::app::input::keyboard::InGameKeyEdge {
                physical: winit::keyboard::KeyCode::Tab,
                logical: &tab,
                unmodified: &tab,
                location: winit::keyboard::KeyLocation::Standard,
                state: edge,
                repeat: false,
                text: None,
            },
            paused_at_event,
        );
    }
    ensure!(
        state.match_state.match_presentation.in_game_menu
            == crate::ui::pause_menu::InGameMenuState::Diplomacy,
        "Tab did not open the Diplomacy dialog"
    );
    Ok(())
}
