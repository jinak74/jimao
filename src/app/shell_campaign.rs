use crate::util::time::Instant;

use super::{App, AppState};
use crate::app::frontend::shell_transition::ShellSlideKind;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::shell_route::ShellRoute;
use crate::audio::sfx::SfxPlayer;
use crate::render::gpu::GpuContext;
use crate::ui::campaign_shell::catalog;
use crate::ui::campaign_shell::screen::{self, Selection};
use crate::ui::campaign_shell::{
    BACK_BUTTON, CAMPAIGN_DIALOG, CAMPAIGN_LIST, CampaignMenu, CampaignShellState, LOAD_BUTTON,
    SAVED_GAME_BUTTON, emblem_slot,
};
use crate::ui::movies_credits_shell::find_family_list;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::menu_page;
use crate::ui::shell::page::{PageCue, PageEvent};
use jimao_gui::Key;

const CAMPAIGN_VOICE_OWNER: u64 = 0xFFFF_FFFF_0000_0094;

fn focused_campaign_button(controller: &DialogController) -> Option<u16> {
    use jimao_gui::{NodeKind, Prop, Value};
    let gui = controller.gui();
    let node = gui.focused_control()?;
    if gui.tree().kind(node).ok()? != NodeKind::Button
        || matches!(gui.get(node, Prop::Visible), Ok(Some(Value::Bool(false))))
        || matches!(gui.get(node, Prop::Enabled), Ok(Some(Value::Bool(false))))
    {
        return None;
    }
    u16::try_from(gui.id_of(node)?).ok()
}

impl App {
    pub(super) fn open_campaign_page(
        frontend: &mut FrontendState,
        options_profile: &RetailOptionsProfile,
        process_assets: &mut ProcessAssets,
    ) {
        Self::destroy_current_shell_dialog(frontend);
        process_assets.refresh_empty_campaigns_if_available();
        let menu = Self::campaign_menu(frontend.frontend_rules.as_ref(), process_assets);
        frontend.campaign = Some(CampaignShellState::open(options_profile.difficulty, menu));
        Self::show_shell_page(frontend, ShellRoute::Campaign, CAMPAIGN_DIALOG);
    }

    fn campaign_menu(
        frontend_rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
    ) -> CampaignMenu {
        use crate::rules::ares_ui_settings::CampaignMenuSettings;
        use crate::ui::campaign_shell::ares_list::AresCampaignList;
        let ares = frontend_rules.is_some_and(crate::rules::ruleset::RuleSet::ares)
            && !crate::util::ra2_launch::enabled()
            && process_assets.client_campaigns().is_none();
        match process_assets.manager() {
            Some(assets) if ares => {
                let settings =
                    CampaignMenuSettings::from_uimd_bytes(assets.get_ref("UIMD.INI"), |_| true);
                let campaigns = process_assets.campaigns();
                if settings.list.list() {
                    CampaignMenu::AresList(AresCampaignList::new(settings.list, campaigns))
                } else {
                    CampaignMenu::from_authored_tracks(settings.buttons, campaigns)
                }
            }
            _ => CampaignMenu::Stock,
        }
    }

    pub(super) fn commit_campaign_back(frontend: &mut FrontendState, repository: &SaveRepository) {
        frontend.campaign = None;
        frontend.campaign_art = None;
        Self::return_to_headquarters(frontend);
    }

    fn campaign_pointer(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        down: Option<bool>,
    ) -> Vec<PageEvent> {
        let Some(campaign) = frontend.campaign.as_ref() else {
            return Vec::new();
        };
        let controller = &mut frontend.shell_controller;
        controller.ensure_active(CAMPAIGN_DIALOG);
        screen::sync(
            controller,
            screen::Layout::new(gpu.config.width, gpu.config.height),
            campaign,
            process_assets.client_campaigns(),
        );
        let (x, y) = match_state.input.cursor_px();
        controller.on_input(crate::app::input::dialog_page::event_at(x, y, down));
        if down.is_none() {
            frontend.shell_status_line.repaint();
        }
        let mut rest = Vec::new();
        for event in
            Self::shell_page_events(frontend, match_state, process_assets, sfx_player, true)
        {
            match event {
                PageEvent::Selected(CAMPAIGN_LIST, row) => {
                    let selected = (frontend.campaign.as_mut())
                        .and_then(|campaign| campaign.list_selected(row as usize));
                    let sound = selected
                        .and_then(|index| process_assets.campaigns()?.get(index))
                        .map(crate::rules::campaigns::CampaignDefinition::hover_sound);
                    if let (Some(sound), Some(sfx), Some(catalog)) =
                        (sound, sfx_player.as_mut(), process_assets.audio_catalog())
                    {
                        sfx.play_registered_sound_spatial(
                            sound,
                            crate::audio::sfx::SpatialGain::CENTRED_FULL,
                            catalog.sounds(),
                        );
                    }
                }
                event => rest.push(event),
            }
        }
        rest
    }

    fn campaign_captured(controller: &DialogController) -> Option<u16> {
        menu_page::pressed_id(controller, CAMPAIGN_DIALOG)
    }

    fn campaign_emblem_hovered(controller: &DialogController) -> Option<usize> {
        menu_page::hovered_id(controller, CAMPAIGN_DIALOG).and_then(emblem_slot)
    }

    pub(super) fn handle_campaign_mouse_move(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) {
        Self::campaign_pointer(gpu, frontend, match_state, process_assets, sfx_player, None);
        if Self::campaign_captured(&frontend.shell_controller).is_none() {
            let under = Self::campaign_emblem_hovered(&frontend.shell_controller);
            if let Some(campaign) = frontend.campaign.as_mut() {
                campaign.pointer_moved(under, Instant::now());
            }
        }
    }

    pub(super) fn handle_campaign_mouse_down(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) {
        Self::campaign_pointer(
            gpu,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            Some(true),
        );
    }

    pub(super) fn handle_campaign_mouse_up(state: &mut AppState) {
        let events = Self::campaign_pointer(
            &state.renderer.gpu,
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            Some(false),
        );
        for event in events {
            if let PageEvent::Activated(id) = event
                && Self::activate_campaign_control(state, id)
            {
                return;
            }
        }
    }

    fn activate_campaign_control(state: &mut AppState, id: u16) -> bool {
        match id {
            BACK_BUTTON => Self::leave_shell_dialog(state, ShellSlideKind::Campaign, |state| {
                App::commit_campaign_back(&mut state.frontend, &state.persistence.repository)
            }),
            LOAD_BUTTON => Self::start_selected_mission(state),
            SAVED_GAME_BUTTON => {
                Self::leave_shell_dialog(
                    state,
                    ShellSlideKind::Campaign,
                    Self::open_load_saved_game_page,
                );
            }
            id => {
                if let Some(difficulty) = screen::DIFFICULTIES.iter().position(|&step| step == id) {
                    Self::set_campaign_difficulty(state, difficulty as i32);
                } else if let Some(slot) = emblem_slot(id) {
                    if let Some(campaign) = state.frontend.campaign.as_mut() {
                        campaign.select_side(slot);
                    }
                } else {
                    return false;
                }
            }
        }
        true
    }

    fn start_selected_mission(state: &mut AppState) {
        let rows = state.process_assets.client_campaigns();
        let selection = state.frontend.campaign.as_ref().and_then(|campaign| {
            screen::selected(&state.frontend.shell_controller, campaign, rows)
        });
        if let Some(selection) = selection.filter(|choice| choice.can_start(rows)) {
            Self::select_campaign(state, selection);
        }
    }

    fn set_campaign_difficulty(state: &mut AppState, value: i32) {
        let rows = state.process_assets.client_campaigns();
        if let Some(campaign) = state.frontend.campaign.as_mut()
            && screen::selected(&state.frontend.shell_controller, campaign, rows)
                .is_some_and(|choice| choice.can_set_difficulty(rows))
            && campaign.set_difficulty(value)
        {
            Self::play_page_cue(
                &mut state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                PageCue::ListClick,
            );
        }
    }

    pub(super) fn campaign_key(state: &mut AppState, key: Key) {
        if matches!(key, Key::Tab | Key::BackTab) {
            state.frontend.shell_controller.on_input(jimao_gui::InputEvent::Key(key));
            return;
        }
        if key == Key::Enter
            && let Some(id) = focused_campaign_button(&state.frontend.shell_controller)
            && Self::activate_campaign_control(state, id)
        {
            return;
        }
        let controller = &mut state.frontend.shell_controller;
        let Some(campaign) = state.frontend.campaign.as_mut() else {
            return;
        };
        match key {
            Key::Enter => Self::start_selected_mission(state),
            Key::Left | Key::Right => {
                let step = if key == Key::Left { -1 } else { 1 };
                let difficulty = campaign.difficulty() + step;
                Self::set_campaign_difficulty(state, difficulty);
            }
            Key::Up | Key::Down if find_family_list(controller, CAMPAIGN_DIALOG).is_none() => {
                let current = campaign.selected_side().unwrap_or(0);
                let slots = 0..crate::ui::campaign_shell::EMBLEMS.len();
                let mut choices = slots.filter(|&slot| campaign.menu().campaign(slot).is_some());
                let chosen = if key == Key::Up {
                    choices.rfind(|&slot| slot < current)
                } else {
                    choices.find(|&slot| slot > current)
                };
                if let Some(slot) = chosen {
                    campaign.select_side(slot);
                }
            }
            _ => catalog::navigate(controller, key),
        }
    }

    pub(super) fn campaign_catalog_wheel(frontend: &mut FrontendState, lines: f32) {
        let controller = &mut frontend.shell_controller;
        if let Some(node) = find_family_list(controller, CAMPAIGN_DIALOG) {
            let now = controller.now();
            controller
                .gui_mut()
                .wheel_list(node, (lines * 3.0) as i32, now);
            controller.gui_mut().drain_events();
        }
    }

    pub(crate) fn release_campaign_slider(controller: &mut DialogController) {
        if Self::campaign_captured(controller).is_some() {
            controller.gui_mut().cancel_pointer();
        }
    }

    fn select_campaign(state: &mut AppState, selection: Selection) {
        let Some(campaign) = state.frontend.campaign.as_mut() else {
            return;
        };
        let difficulty = campaign.difficulty();
        let loaded = matches!(selection, Selection::AresListed(_));
        let voice = campaign.take_selection_voice().filter(|_| !loaded);
        if !loaded {
            state.persistence.arm_initial_campaign_save();
        }
        state.persistence.options_profile.difficulty = difficulty;
        if let Some(slot) = voice {
            Self::play_campaign_voice(
                &state.process_assets,
                &mut state.audio.sfx_player,
                campaign.menu(),
                slot,
            );
        }
        Self::leave_shell_dialog(state, ShellSlideKind::Campaign, move |state| {
            App::commit_campaign_start(state, selection)
        });
    }

    fn commit_campaign_start(state: &mut AppState, selection: Selection) {
        let mut clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
        let startup = state.process_assets.campaigns().and_then(|campaigns| {
            use crate::app::match_bootstrap::CampaignLaunchOptions;
            let profile = &state.persistence.options_profile;
            let (index, difficulty, options) = match selection {
                Selection::Emblem(slot) => (
                    campaigns.find_index(
                        state
                            .frontend
                            .campaign
                            .as_ref()?
                            .menu()
                            .campaign(slot)?
                            .battle,
                    )?,
                    profile.difficulty,
                    CampaignLaunchOptions::for_speed_control(
                        state.frontend.campaign_speed_control,
                        profile.game_speed,
                    ),
                ),
                Selection::AresListed(index) => (
                    index,
                    profile.difficulty,
                    CampaignLaunchOptions::for_speed_control(
                        state.frontend.campaign_speed_control,
                        profile.game_speed,
                    ),
                ),
                Selection::Listed(index) => {
                    let row = state.process_assets.client_campaigns()?.get(index)?;
                    (
                        index,
                        if row.no_difficulty {
                            1
                        } else {
                            profile.difficulty
                        },
                        Some(CampaignLaunchOptions {
                            game_speed: profile.game_speed.max(1),
                            build_off_ally: row.build_off_ally,
                            scenario_directory: None,
                        }),
                    )
                }
            };
            crate::app::match_bootstrap::prepare_campaign_startup_at_index(
                campaigns, index, difficulty, None, options, &mut clock,
            )
        });
        let Some(startup) = startup else {
            log::warn!("The selected campaign is unavailable");
            Self::commit_campaign_back(&mut state.frontend, &state.persistence.repository);
            return;
        };
        state.frontend.campaign = None;
        state.frontend.campaign_art = None;
        Self::destroy_current_shell_dialog(&mut state.frontend);
        state.frontend.shell_route = ShellRoute::MainMenu;
        state.frontend.shell_first_paint_slide = None;
        let request = crate::app::loading::pump::LoadingRequest::campaign(startup);
        Self::start_campaign_scenario(state, request);
    }

    pub(super) fn start_campaign_scenario(
        state: &mut AppState,
        request: crate::app::loading::pump::LoadingRequest,
    ) {
        let movie = (|| -> anyhow::Result<Option<String>> {
            let (Some(assets), Some(rules), Some(config)) = (
                state.process_assets.manager(),
                state.process_assets.native_rules(),
                state.platform.game_config.as_ref(),
            ) else {
                return Ok(None);
            };
            let loaded = crate::map::source::load_map_by_name_or_path_with_assets(
                &config.paths.ra2_dir,
                request.selected_map_file(),
                assets,
            )?;
            let Some(basic) = loaded.map.ini.section("Basic") else {
                return Ok(None);
            };
            let movies = rules.movies();
            let intro = basic.read_movie("Intro", -1, movies);
            let selected = if intro == -1 {
                basic.read_movie("Brief", -1, movies)
            } else {
                intro
            };
            Ok(movies.name(selected).map(str::to_owned))
        })()
        .unwrap_or_else(|error| {
            log::warn!("Campaign Intro/Brief lookup failed: {error:#}");
            None
        });
        state.match_state.input.zoom_level = 1.0;
        state.match_state.input.zoom_target = 1.0;
        if let Some(movie) = movie {
            state.audio.stop_theme();
            Self::start_fullscreen_movie(
                state,
                &movie,
                crate::app::frontend::fullscreen_movie::MovieReturn::CampaignStart(Box::new(
                    request,
                )),
            );
        } else {
            crate::app::loading::pump::begin_loading(state, request);
        }
    }

    fn play_campaign_voice(
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        menu: &CampaignMenu,
        slot: usize,
    ) {
        let (Some(sfx), Some(catalog)) = (sfx_player, process_assets.audio_catalog()) else {
            return;
        };
        let Some(voice) = menu.voice(slot, process_assets.campaigns()) else {
            return;
        };
        sfx.play_animation_sound_spatial(
            CAMPAIGN_VOICE_OWNER,
            voice,
            crate::audio::sfx::SpatialGain::CENTRED_FULL,
            catalog.sounds(),
        );
    }

    pub(crate) fn campaign_voice_playing(sfx_player: &mut Option<SfxPlayer>) -> bool {
        sfx_player
            .as_mut()
            .is_some_and(|sfx| sfx.owner_sound_live(CAMPAIGN_VOICE_OWNER))
    }

    pub(super) fn poll_campaign(
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) -> Option<Instant> {
        if crate::app::frontend::shell_transition::shell_slide_running(frontend) {
            return None;
        }
        let now = Instant::now();
        let campaign = frontend.campaign.as_mut()?;
        let voice = campaign.take_due_voice(now);
        campaign.advance_emblems(now, [1; 4]);
        let deadline = campaign.next_deadline();
        if let Some(slot) = voice {
            Self::play_campaign_voice(process_assets, sfx_player, campaign.menu(), slot);
        }
        deadline
    }
}
